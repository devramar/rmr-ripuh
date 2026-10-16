use crate::config::RipuhPaths;

pub fn render_sudoers(paths:&RipuhPaths)->String{
    let helper=paths.privileged_binary.display();
    format!("# Managed by RIPUH. Manual edits will be replaced by `ripuh install`.\nDefaults:updater env_keep += \"RIPUH_HOOK_DEPTH\"\nupdater ALL=(root) NOPASSWD: {helper} updater process\nupdater ALL=(root) NOPASSWD: {helper} service start *\nupdater ALL=(root) NOPASSWD: {helper} service stop *\nupdater ALL=(root) NOPASSWD: {helper} service restart *\n")
}
