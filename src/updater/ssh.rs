use crate::config::RipuhPaths;

pub const DEPLOY_USER:&str="deploy";
pub const UPDATER_USER:&str="updater";

/// OpenSSH drop-in for an upload-only SFTP account. The user is chrooted at `/srv/ripuh`
/// and can only reach the writable `/incoming` subtree exposed by the installer.
pub fn render_sshd_dropin(paths:&RipuhPaths)->String{
    let keys=paths.ssh_dir.join("deploy_authorized_keys");
    format!("Match User {DEPLOY_USER}\n    PasswordAuthentication no\n    KbdInteractiveAuthentication no\n    PubkeyAuthentication yes\n    AuthorizedKeysFile {}\n    ChrootDirectory {}\n    ForceCommand internal-sftp -d /incoming\n    AllowTcpForwarding no\n    AllowAgentForwarding no\n    AllowStreamLocalForwarding no\n    X11Forwarding no\n    PermitTTY no\n    PermitTunnel no\nMatch all\n",keys.display(),paths.ingress_root.display())
}
