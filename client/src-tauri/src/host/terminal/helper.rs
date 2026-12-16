//! 服务里的被控端（SYSTEM）开终端：以控制台会话里登录的用户的身份运行助手进程 `airhand.exe --terminal <列> <行>`，
//! 终端（ConPTY + shell）开在助手里（见 [`super::conpty`]）。ConPTY 的宿主和里面的程序要是同一个用户：SYSTEM 开的伪终端
//! 里跑不了用户的程序（`CreateProcessAsUser` 加伪终端的属性起不来）。
//!
//! 被控端和助手之间是两个匿名管道，接在助手的标准输入输出上（只让助手继承这两个句柄，`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`：
//! 被控端别的可继承的句柄不能落到用户的进程里）：
//!
//! * 标准输出：终端的输出，原样的字节；
//! * 标准输入：一条一条的消息，`类型 u8 | 长度 u32 LE | 内容`：[`DATA`] 键盘输入，[`RESIZE`] 改大小（`列 u16 LE | 行 u16 LE`），
//!   [`CLOSE`] 结束终端；
//! * shell 退出了，助手把剩下的输出写完，以 shell 的退出码退出。被控端没了（标准输入读到结尾）助手也结束 shell、退出。
//!
//! 环境变量是那个用户的（`CreateEnvironmentBlock`），当前目录是他的主目录。没有人登录（停在登录界面）时开不了
//! （`TermError::NoUser`）。

use std::fs::File;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use airhand_link::host::{Pty, PtyControl, SpawnError};
use airhand_proto::terminal::{TermError, TermSize};
use tracing::warn;
use windows::Win32::Foundation::{ERROR_NO_TOKEN, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, TerminateProcess, WaitForSingleObject,
};

use crate::host::user_process::{self, Owned};

/// 标准输入上的消息：键盘输入
const DATA: u8 = 1;
/// 改大小
const RESIZE: u8 = 2;
/// 结束终端
const CLOSE: u8 = 3;
/// 一条消息最多这么长（被控端一条输入最多 16 KiB）
const MAX_MESSAGE: usize = 1 << 20;
/// 让助手结束之后最多等这么久，还不退出就直接结束它
const KILL_WAIT: Duration = Duration::from_secs(3);

fn message(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(5 + payload.len());
    m.push(kind);
    m.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    m.extend_from_slice(payload);
    m
}

// ───────────────────────────── 被控端一侧 ─────────────────────────────

/// 往助手的标准输入写的（键盘输入和控制消息共用一个管道）
type Input = Arc<Mutex<File>>;

fn send(input: &Input, kind: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut f = input.lock().unwrap_or_else(|e| e.into_inner());
    f.write_all(&message(kind, payload))?;
    f.flush()
}

/// 键盘输入：打成 [`DATA`] 消息
struct HelperWriter(Input);

impl Write for HelperWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        send(&self.0, DATA, buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct HelperControl {
    input: Input,
    process: Arc<Owned>,
}

impl PtyControl for HelperControl {
    fn resize(&self, size: TermSize) -> std::io::Result<()> {
        let size = size.sanitized();
        let mut p = size.cols.to_le_bytes().to_vec();
        p.extend_from_slice(&size.rows.to_le_bytes());
        send(&self.input, RESIZE, &p)
    }

    fn wait(&self) -> Option<i32> {
        unsafe { WaitForSingleObject(self.process.0, INFINITE) };
        let mut code = 0u32;
        unsafe { GetExitCodeProcess(self.process.0, &mut code) }
            .is_ok()
            .then_some(code as i32)
    }

    fn kill(&self) {
        // 请助手结束终端（它会关掉伪终端、退出）；它一直不退出就直接结束它（伪终端随之关掉）。
        // 写不进去（助手已经退出了、管道满了）也没关系
        let input = self.input.clone();
        let process = self.process.clone();
        let _ = std::thread::Builder::new()
            .name("terminal-kill".into())
            .spawn(move || {
                let _ = send(&input, CLOSE, &[]);
                let waited =
                    unsafe { WaitForSingleObject(process.0, KILL_WAIT.as_millis() as u32) };
                if waited != WAIT_OBJECT_0 {
                    warn!("the terminal helper didn't exit, terminating it");
                    unsafe {
                        let _ = TerminateProcess(process.0, 1);
                    }
                }
            });
    }
}

/// 以控制台会话里登录的用户的身份开一个终端（见模块说明）。`configured`：config.toml 的 `terminal_shell`
pub fn spawn_as_user(size: TermSize, configured: Option<&str>) -> Result<Pty, SpawnError> {
    let token = user_process::user_token().map_err(|e| {
        // 没有人登录（登录界面、锁屏前注销了）
        if e.code() == ERROR_NO_TOKEN.to_hresult() {
            return SpawnError::new(TermError::NoUser);
        }
        SpawnError {
            error: TermError::NoUser,
            detail: Some(format!("WTSQueryUserToken: {e}")),
        }
    })?;
    let size = size.sanitized();
    let mut cmdline = format!("--terminal {} {}", size.cols, size.rows);
    if let Some(shell) = configured {
        // 命令行里的 shell 放在最后，原样交给助手（见 helper_main）
        cmdline.push_str(" -- ");
        cmdline.push_str(shell);
    }
    let child =
        user_process::launch(&token, &cmdline).map_err(|e| SpawnError::failed(format!("{e:#}")))?;
    let input: Input = Arc::new(Mutex::new(child.input));
    Ok(Pty {
        reader: Box::new(child.output),
        writer: Box::new(HelperWriter(input.clone())),
        control: Arc::new(HelperControl {
            input,
            process: Arc::new(child.process),
        }),
    })
}

// ───────────────────────────── 助手一侧 ─────────────────────────────

/// `airhand.exe --terminal <列> <行> [-- <shell 的命令行>]`：以登录的用户的身份运行，开终端，经标准输入输出和被控端说话
/// （见模块说明）。返回退出码（shell 的）
pub fn helper_main(args: &[String]) -> i32 {
    let num = |i: usize| args.get(i).and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
    let size = TermSize {
        cols: num(0),
        rows: num(1),
    }
    .sanitized();
    // `--` 之后的是 shell 的命令行（被控端原样放在最后的）：从原始命令行里取，不拆开、不去引号
    let raw = std::env::args_os().collect::<Vec<_>>();
    let configured = raw
        .iter()
        .position(|a| a == "--")
        .map(|_| shell_from_command_line())
        .filter(|s| !s.is_empty());
    let pty = match super::conpty::spawn(size, configured.as_deref()) {
        Ok(p) => p,
        Err(e) => {
            // 告诉控制端为什么（输出里显示）
            let mut out = std::io::stdout();
            let _ = writeln!(out, "\r\nAirhand: {}\r", e.detail.unwrap_or_default());
            let _ = out.flush();
            return 1;
        }
    };
    let Pty {
        mut reader,
        mut writer,
        control,
    } = pty;
    // 终端的输出 → 标准输出
    let copier = std::thread::spawn(move || {
        let mut out = std::io::stdout();
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out.write_all(&buf[..n]).and_then(|()| out.flush()).is_err() {
                        // 被控端不读了：没必要再跑下去
                        break;
                    }
                }
            }
        }
    });
    // 标准输入 → 终端（读到结尾、被要求结束时结束 shell）
    let input_control = control.clone();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut head = [0u8; 5];
        let mut body = Vec::new();
        loop {
            if stdin.read_exact(&mut head).is_err() {
                break;
            }
            let len = u32::from_le_bytes(head[1..5].try_into().unwrap()) as usize;
            if len > MAX_MESSAGE {
                break;
            }
            body.resize(len, 0);
            if stdin.read_exact(&mut body).is_err() {
                break;
            }
            match head[0] {
                DATA => {
                    if writer
                        .write_all(&body)
                        .and_then(|()| writer.flush())
                        .is_err()
                    {
                        break;
                    }
                }
                RESIZE if body.len() == 4 => {
                    let cols = u16::from_le_bytes([body[0], body[1]]);
                    let rows = u16::from_le_bytes([body[2], body[3]]);
                    let _ = input_control.resize(TermSize { cols, rows });
                }
                CLOSE => break,
                _ => {}
            }
        }
        input_control.kill();
    });
    let code = control.wait();
    // 剩下的输出写完（伪终端关掉了，读得到结尾）
    let _ = copier.join();
    code.unwrap_or(1)
}

/// 原始命令行里 ` -- ` 之后的部分（shell 的命令行，原样）
fn shell_from_command_line() -> String {
    let raw = unsafe { windows::Win32::System::Environment::GetCommandLineW() };
    let line = unsafe { raw.to_string() }.unwrap_or_default();
    line.split_once(" -- ")
        .map(|(_, s)| s.trim().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_framed() {
        assert_eq!(message(DATA, b"ab"), [1, 2, 0, 0, 0, b'a', b'b']);
        assert_eq!(message(CLOSE, &[]), [3, 0, 0, 0, 0]);
    }

    /// 和单窗口采集共用助手启动逻辑。检查命令行、两个管道和助手退出码。
    #[test]
    #[ignore]
    fn terminal_helper_runs_a_shell() {
        let mut child = user_process::test_child("--terminal 80 25 -- cmd.exe /D /Q").unwrap();
        child
            .input
            .write_all(&message(DATA, b"echo airhand-%COLORTERM%\r\nexit 7\r\n"))
            .unwrap();
        let mut code = 0;
        unsafe {
            if WaitForSingleObject(child.process.0, 5000) != WAIT_OBJECT_0 {
                let _ = TerminateProcess(child.process.0, 1);
                panic!("terminal helper didn't exit");
            }
            GetExitCodeProcess(child.process.0, &mut code).unwrap();
        }
        assert_eq!(code, 7);
        let mut output = Vec::new();
        child.output.read_to_end(&mut output).unwrap();
        assert!(String::from_utf8_lossy(&output).contains("airhand-truecolor"));
    }
}
