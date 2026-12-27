//! Starting other programs.

use std::process::Command;

/// Keeps Windows from opening a console window for `command`. The window application has no
/// console of its own, so every console program it starts (`cmd`, `reg`, a plugin) would
/// otherwise flash or keep one. Piped and redirected output is not affected. Does nothing on
/// other systems.
pub fn hide_console(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
