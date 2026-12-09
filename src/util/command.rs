//! Process execution boundary used by platform integrations and tests.
//!
//! RIPUH deliberately represents commands as argv vectors rather than shell strings. This keeps
//! host mutations inspectable, avoids accidental shell interpretation, and gives tests a single
//! fakeable seam for external process behavior.

use crate::error::{Result, RipuhError, io_error};
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandInput {
    Bytes(Vec<u8>),
    /// The parent opens the file before spawning the child. This lets an operator-readable file
    /// stream into `sudo ripuh-priv` without asking the privileged helper to trust its path.
    File(PathBuf),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandSpec {
    program: OsString,
    args: Vec<OsString>,
    current_dir: Option<PathBuf>,
    stdin: Option<CommandInput>,
    env: Vec<(OsString, OsString)>,
}

impl CommandSpec {
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            current_dir: None,
            stdin: None,
            env: Vec::new(),
        }
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn current_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.current_dir = Some(path.into());
        self
    }

    pub fn stdin_bytes(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.stdin = Some(CommandInput::Bytes(bytes.into()));
        self
    }

    pub fn stdin_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.stdin = Some(CommandInput::File(path.into()));
        self
    }

    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn program(&self) -> &OsStr {
        &self.program
    }

    pub fn args_ref(&self) -> &[OsString] {
        &self.args
    }

    pub fn stdin_ref(&self) -> Option<&CommandInput> {
        self.stdin.as_ref()
    }

    pub fn env_ref(&self) -> &[(OsString, OsString)] {
        &self.env
    }

    pub fn display(&self) -> String {
        std::iter::once(self.program.to_string_lossy().into_owned())
            .chain(self.args.iter().map(|arg| shell_quote_for_display(arg)))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn shell_quote_for_display(value: &OsStr) -> String {
    let value = value.to_string_lossy();
    let is_simple = value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "-._/:=@".contains(character));

    if is_simple {
        value.into_owned()
    } else {
        format!("{value:?}")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandOutput {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl CommandOutput {
    pub fn success(stdout: impl Into<Vec<u8>>) -> Self {
        Self {
            code: Some(0),
            stdout: stdout.into(),
            stderr: Vec::new(),
        }
    }

    pub fn failure(code: i32, stderr: impl Into<Vec<u8>>) -> Self {
        Self {
            code: Some(code),
            stdout: Vec::new(),
            stderr: stderr.into(),
        }
    }

    pub fn is_success(&self) -> bool {
        self.code == Some(0)
    }

    pub fn stdout_string(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim().to_owned()
    }

    pub fn stderr_string(&self) -> String {
        String::from_utf8_lossy(&self.stderr).trim().to_owned()
    }

    pub fn ensure_success(self, spec: &CommandSpec) -> Result<Self> {
        if self.is_success() {
            return Ok(self);
        }

        Err(RipuhError::CommandFailed {
            program: spec.display(),
            code: self.code,
            stderr: self.stderr_string(),
        })
    }
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput>;
    fn run_passthrough(&self, spec: &CommandSpec) -> Result<CommandOutput>;
    /// Stream output while retaining a bounded stderr tail for transport diagnostics.
    fn run_streaming(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        self.run_passthrough(spec)
    }
}

#[derive(Default)]
pub struct ProcessCommandRunner;

impl ProcessCommandRunner {
    fn command(spec: &CommandSpec) -> Command {
        let mut command = Command::new(spec.program());
        command.args(spec.args_ref());

        if let Some(directory) = &spec.current_dir {
            command.current_dir(directory);
        }
        for (key, value) in spec.env_ref() {
            command.env(key, value);
        }

        command
    }

    fn configure_stdin(command: &mut Command, spec: &CommandSpec) -> Result<Option<Vec<u8>>> {
        match spec.stdin_ref() {
            None => {
                command.stdin(Stdio::null());
                Ok(None)
            }
            Some(CommandInput::Bytes(bytes)) => {
                command.stdin(Stdio::piped());
                Ok(Some(bytes.clone()))
            }
            Some(CommandInput::File(path)) => {
                // Open before spawn/sudo. The privileged child therefore receives an already-open
                // stream and never needs to dereference a caller-controlled path as root.
                let file = File::open(path).map_err(|error| io_error(path, error))?;
                command.stdin(Stdio::from(file));
                Ok(None)
            }
        }
    }

    fn write_pending_stdin(
        child: &mut std::process::Child,
        spec: &CommandSpec,
        pending: Option<Vec<u8>>,
    ) -> Result<()> {
        let Some(input) = pending else {
            return Ok(());
        };

        let mut stdin = child.stdin.take().ok_or_else(|| {
            RipuhError::Message(format!("failed to open stdin for {}", spec.display()))
        })?;
        stdin.write_all(&input)?;
        Ok(())
    }
}

impl CommandRunner for ProcessCommandRunner {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        tracing::debug!(command = %spec.display(), "executing command");
        let mut command = Self::command(spec);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let pending = Self::configure_stdin(&mut command, spec)?;
        let mut child = command.spawn()?;
        // Drain stdout/stderr while writing a payload. A rejected SSH connection
        // may close stdin immediately; preserve its actual exit code and stderr
        // rather than losing them to BrokenPipe before the child is reaped.
        let writer = if let Some(input) = pending {
            let mut stdin = child.stdin.take().expect("piped stdin");
            Some(std::thread::spawn(move || stdin.write_all(&input)))
        } else {
            None
        };
        let output = child.wait_with_output();
        let write_result = writer
            .map(|writer| {
                writer
                    .join()
                    .map_err(|_| RipuhError::Message("command stdin writer panicked".to_owned()))
            })
            .transpose()?;
        let output = output?;
        if output.status.success() {
            let _ = write_result.transpose()?;
        }

        Ok(CommandOutput {
            code: output.status.code(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    fn run_passthrough(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        tracing::debug!(command = %spec.display(), "executing passthrough command");
        let mut command = Self::command(spec);
        command.stdout(Stdio::inherit()).stderr(Stdio::inherit());

        let pending = match spec.stdin_ref() {
            None => {
                command.stdin(Stdio::inherit());
                None
            }
            Some(CommandInput::Bytes(bytes)) => {
                command.stdin(Stdio::piped());
                Some(bytes.clone())
            }
            Some(CommandInput::File(path)) => {
                let file = File::open(path).map_err(|error| io_error(path, error))?;
                command.stdin(Stdio::from(file));
                None
            }
        };

        let mut child = command.spawn()?;
        Self::write_pending_stdin(&mut child, spec, pending)?;
        let status = child.wait()?;
        Ok(CommandOutput {
            code: status.code(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    }

    fn run_streaming(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        // This path is for terminal SSH, never for transferring stdin payloads.
        // OpenSSH handles terminal authentication and Ctrl-C itself.
        if spec.stdin_ref().is_some() {
            return Err(RipuhError::Message(
                "streaming commands do not accept input payloads".to_owned(),
            ));
        }
        let mut child = Self::command(spec)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stderr = child.stderr.take().expect("piped stderr");
        let mut tail = Vec::new();
        let mut buffer = [0_u8; 4096];
        let read_result = (|| -> std::io::Result<()> {
            loop {
                let count = stderr.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                // Do not abandon the child if the caller closed its stderr pipe.
                let _ = std::io::stderr().write_all(&buffer[..count]);
                tail.extend_from_slice(&buffer[..count]);
                if tail.len() > 16384 {
                    let excess = tail.len() - 16384;
                    drop(tail.drain(..excess));
                }
            }
            Ok(())
        })();
        if read_result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        read_result?;
        Ok(CommandOutput {
            code: status.code(),
            stdout: Vec::new(),
            stderr: tail,
        })
    }
}

/// Deterministic test runner. Every call is recorded and consumes one queued output.
#[derive(Default)]
pub struct RecordingCommandRunner {
    calls: Mutex<Vec<CommandSpec>>,
    outputs: Mutex<VecDeque<CommandOutput>>,
}

impl RecordingCommandRunner {
    pub fn with_outputs(outputs: impl IntoIterator<Item = CommandOutput>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            outputs: Mutex::new(outputs.into_iter().collect()),
        }
    }

    pub fn push_output(&self, output: CommandOutput) {
        self.outputs
            .lock()
            .expect("outputs mutex poisoned")
            .push_back(output);
    }

    pub fn calls(&self) -> Vec<CommandSpec> {
        self.calls.lock().expect("calls mutex poisoned").clone()
    }

    fn execute(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        self.calls
            .lock()
            .expect("calls mutex poisoned")
            .push(spec.clone());

        Ok(self
            .outputs
            .lock()
            .expect("outputs mutex poisoned")
            .pop_front()
            .unwrap_or_else(|| CommandOutput::success(b"".to_vec())))
    }
}

impl CommandRunner for RecordingCommandRunner {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        self.execute(spec)
    }

    fn run_passthrough(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        self.execute(spec)
    }
}
