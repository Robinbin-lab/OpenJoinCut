//! 子进程封装。
//!
//! 关键点：GUI 程序（`windows_subsystem = "windows"`）里 spawn 控制台程序时，
//! 如果不加 `CREATE_NO_WINDOW`，**每个子进程都会闪一个黑色命令行窗口**。
//! ffprobe / ffmpeg 调用很密集，必须统一走这里。

use std::process::Command;

/// Windows: 不创建控制台窗口
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 构造一个"安静"的命令（Windows 上不弹控制台，其他平台等价于 `Command::new`）
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(test)]
mod tests {
    #[test]
    fn can_build_command() {
        let c = super::command("ffmpeg");
        // 只验证能构造，不实际执行
        let _ = c.get_program();
    }
}
