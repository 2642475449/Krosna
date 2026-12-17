use std::process::Command as StdCommand;

pub fn git_command() -> StdCommand {
    let mut cmd = StdCommand::new("git");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd
}
