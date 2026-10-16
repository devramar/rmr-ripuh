use crate::error::{Result, RipuhError};
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandSpec {
    program: OsString,
    args: Vec<OsString>,
    current_dir: Option<PathBuf>,
    stdin: Option<Vec<u8>>,
}

impl CommandSpec {
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            current_dir: None,
            stdin: None,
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
        self.stdin = Some(bytes.into());
        self
    }

    pub fn program(&self) -> &OsStr {
        &self.program
    }

    pub fn args_ref(&self) -> &[OsString] {
        &self.args
    }

    pub fn stdin_ref(&self) -> Option<&[u8]> {
        self.stdin.as_deref()
    }

    pub fn display(&self) -> String {
        std::iter::once(self.program.to_string_lossy().into_owned())
            .chain(self.args.iter().map(|a| shell_quote_for_display(a)))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn shell_quote_for_display(value: &OsStr) -> String {
    let s = value.to_string_lossy();
    if s.chars().all(|c| c.is_ascii_alphanumeric() || "-._/:=@".contains(c)) {
        s.into_owned()
    } else {
        format!("{:?}", s)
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
            Ok(self)
        } else {
            Err(RipuhError::CommandFailed {
                program: spec.display(),
                code: self.code,
                stderr: self.stderr_string(),
            })
        }
    }
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput>;
    fn run_passthrough(&self, spec: &CommandSpec) -> Result<CommandOutput>;
}

#[derive(Default)]
pub struct ProcessCommandRunner;

impl ProcessCommandRunner {
    fn command(spec: &CommandSpec) -> Command {
        let mut command = Command::new(spec.program());
        command.args(spec.args_ref());
        if let Some(dir) = &spec.current_dir {
            command.current_dir(dir);
        }
        command
    }
}

impl CommandRunner for ProcessCommandRunner {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        tracing::debug!(command = %spec.display(), "executing command");
        let mut command = Self::command(spec);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        if spec.stdin_ref().is_some() {
            command.stdin(Stdio::piped());
        } else {
            command.stdin(Stdio::null());
        }

        let mut child = command.spawn()?;
        if let Some(input) = spec.stdin_ref() {
            let mut stdin = child.stdin.take().ok_or_else(|| {
                RipuhError::Message(format!("failed to open stdin for {}", spec.display()))
            })?;
            stdin.write_all(input)?;
        }
        let output = child.wait_with_output()?;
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
        if spec.stdin_ref().is_some() {
            command.stdin(Stdio::piped());
        } else {
            command.stdin(Stdio::inherit());
        }

        let mut child = command.spawn()?;
        if let Some(input) = spec.stdin_ref() {
            let mut stdin = child.stdin.take().ok_or_else(|| {
                RipuhError::Message(format!("failed to open stdin for {}", spec.display()))
            })?;
            stdin.write_all(input)?;
        }
        let status = child.wait()?;
        Ok(CommandOutput {
            code: status.code(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    }
}

/// Deterministic test runner. Every call is recorded and consumes one queued output.
/// If no output is queued, success with empty stdout is returned.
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
        self.outputs.lock().expect("outputs mutex poisoned").push_back(output);
    }

    pub fn calls(&self) -> Vec<CommandSpec> {
        self.calls.lock().expect("calls mutex poisoned").clone()
    }

    fn execute(&self, spec: &CommandSpec) -> Result<CommandOutput> {
        self.calls.lock().expect("calls mutex poisoned").push(spec.clone());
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
