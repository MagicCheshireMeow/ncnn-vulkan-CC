

pub mod manager;

pub use manager::ProcessManager;


#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;


pub fn hidden_command<S: AsRef<std::ffi::OsStr>>(program: S) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;


    #[cfg(windows)]
    #[test]
    fn create_no_window_flag_matches_win32_value() {
        assert_eq!(CREATE_NO_WINDOW, 0x0800_0000);
    }


    #[test]
    fn hidden_command_still_spawns_and_captures_stdout() {
        #[cfg(windows)]
        let (program, args): (&str, &[&str]) = ("cmd", &["/C", "echo h3-hidden-ok"]);
        #[cfg(not(windows))]
        let (program, args): (&str, &[&str]) = ("sh", &["-c", "echo h3-hidden-ok"]);
        let output = hidden_command(program)
            .args(args)
            .output()
            .expect("隐藏窗口命令应能正常启动");
        assert!(output.status.success(), "子进程应正常退出");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("h3-hidden-ok"), "stdout 捕获应不受影响: {}", text);
    }
}
