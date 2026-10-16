//! OpenSSH policy for the upload-only deployment account.

use crate::config::RipuhPaths;

pub const DEPLOY_USER: &str = "deploy";

pub fn render_sshd_dropin(paths: &RipuhPaths, keys: &std::path::Path) -> String {
    format!(
        "Match User {DEPLOY_USER}\n\
         \x20   PasswordAuthentication no\n\
         \x20   KbdInteractiveAuthentication no\n\
         \x20   PubkeyAuthentication yes\n\
         \x20   AuthorizedKeysFile {}\n\
         \x20   ChrootDirectory {}\n\
         \x20   ForceCommand internal-sftp -d /incoming\n\
         \x20   AllowTcpForwarding no\n\
         \x20   AllowAgentForwarding no\n\
         \x20   AllowStreamLocalForwarding no\n\
         \x20   X11Forwarding no\n\
         \x20   PermitTTY no\n\
         \x20   PermitTunnel no\n\
         Match all\n",
        keys.display(),
        paths.ingress_root.display(),
    )
}
