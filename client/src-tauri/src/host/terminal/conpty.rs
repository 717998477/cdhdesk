//! Windows 的伪终端（ConPTY）：在本进程里开。被控端在托盘进程里运行（仅为当前用户安装、调试构建）时直接用它；
//! 服务里的被控端（SYSTEM）经助手进程（[`super::helper`]），助手里用的也是它。
//!
//! 两个匿名管道接到伪终端上，shell 带着 `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` 启动。shell 退出之后要关掉伪终端
//! （`ClosePseudoConsole`），输出的管道才读得到结尾；关掉时还连在上面的程序（shell 启动的 node、python……）
//! 被结束。

mod backend;

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use airhand_link::host::{Pty, PtyControl, SpawnError};
use airhand_proto::terminal::TermSize;
use tracing::info;
use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows::Win32::System::Console::{COORD, HPCON};
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    INFINITE, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use self::backend::Console;
use crate::host::user_process::{AttrList, Owned, pipe, wide};

fn coord(size: TermSize) -> COORD {
    let size = size.sanitized();
    COORD {
        X: size.cols as i16,
        Y: size.rows as i16,
    }
}

/// PATH 里的 `name`
fn find_in_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// 用哪个 shell（一整条命令行）：配置的（原样用）；PowerShell 7（PATH 里，或者默认安装位置）；Windows PowerShell；cmd
pub(super) fn shell_command(configured: Option<&str>) -> String {
    if let Some(s) = configured {
        return s.trim().to_string();
    }
    let quoted = |p: &Path| format!("\"{}\" -NoLogo", p.display());
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let pwsh = find_in_path("pwsh.exe").or_else(|| {
        program_files
            .map(|p| p.join(r"PowerShell\7\pwsh.exe"))
            .filter(|p| p.is_file())
    });
    if let Some(p) = pwsh {
        return quoted(&p);
    }
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
    let powershell = PathBuf::from(windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    if powershell.is_file() {
        return quoted(&powershell);
    }
    std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into())
}

/// 本进程的环境变量加上 `extra`（同名的换掉），排好序（不分大小写），写成 `CreateProcess` 要的环境块
fn env_block(extra: &[(&str, &str)]) -> Vec<u16> {
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(k, _)| !extra.iter().any(|(e, _)| k.eq_ignore_ascii_case(e)))
        .collect();
    vars.extend(extra.iter().map(|(k, v)| (k.into(), v.into())));
    vars.sort_by_key(|(k, _)| k.to_ascii_uppercase());
    let mut block = Vec::new();
    for (k, v) in vars {
        block.extend(k.encode_wide());
        block.push(b'=' as u16);
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// 开着的伪终端和里面的 shell
struct Control {
    /// 伪终端（关掉了是 `None`）
    console: Mutex<Option<Console>>,
    process: Owned,
}

impl Control {
    /// 关掉伪终端：输出的管道读到结尾，还连在上面的程序被结束
    fn close(&self) {
        let console = self
            .console
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        drop(console);
    }
}

impl PtyControl for Control {
    fn resize(&self, size: TermSize) -> std::io::Result<()> {
        let console = self.console.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = console.as_ref() {
            c.resize(coord(size)).map_err(std::io::Error::other)?;
        }
        Ok(())
    }

    fn wait(&self) -> Option<i32> {
        unsafe { WaitForSingleObject(self.process.0, INFINITE) };
        let mut code = 0u32;
        let ok = unsafe { GetExitCodeProcess(self.process.0, &mut code) }.is_ok();
        // shell 退出了：关掉伪终端，输出读得到结尾（读线程一直在读，关得掉）
        self.close();
        ok.then_some(code as i32)
    }

    fn kill(&self) {
        // shell 一结束，等它的线程就关掉伪终端（连在上面的别的程序随之结束）
        unsafe {
            let _ = TerminateProcess(self.process.0, 1);
        }
    }
}

/// 在本进程里开一个伪终端，跑 shell（`configured`：config.toml 的 `terminal_shell`）。当前目录是用户的主目录
pub fn spawn(size: TermSize, configured: Option<&str>) -> Result<Pty, SpawnError> {
    let command = shell_command(configured);
    let dir = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name("conpty"));
    spawn_command(size, &command, dir.as_deref())
        .map_err(|e| SpawnError::failed(format!("{command}: {e}")))
}

fn spawn_command(size: TermSize, command: &str, dir: Option<&Path>) -> windows::core::Result<Pty> {
    // 伪终端从 input 读键盘输入、往 output 写输出；这两头交给它之后本进程就不要了
    let (input, to_input) = pipe()?;
    let (from_output, output) = pipe()?;
    let console = Console::new(dir, coord(size), input.0, output.0)?;
    drop((input, output));
    let mut attrs = AttrList::new(1)?;
    // PSEUDOCONSOLE 的值就是 HPCON 本身（不是指向它的指针）
    attrs.set(
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
        console.handle.0 as *const core::ffi::c_void,
        size_of::<HPCON>(),
    )?;
    let si = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            // 标准输入输出明确地不给：不然 shell 可能继承到本进程重定向过的句柄，不用伪终端
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: INVALID_HANDLE_VALUE,
            hStdOutput: INVALID_HANDLE_VALUE,
            hStdError: INVALID_HANDLE_VALUE,
            ..Default::default()
        },
        lpAttributeList: attrs.ptr(),
    };
    let env = env_block(&[("COLORTERM", "truecolor"), ("TERM_PROGRAM", "Airhand")]);
    let home = std::env::var_os("USERPROFILE").map(wide);
    let mut cmdline = wide(command);
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(cmdline.as_mut_ptr())),
            None,
            None,
            false,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            Some(env.as_ptr().cast()),
            home.as_ref().map_or(PCWSTR::null(), |h| PCWSTR(h.as_ptr())),
            &si.StartupInfo,
            &mut pi,
        )?;
    }
    drop(attrs);
    drop(Owned(pi.hThread));
    info!(pid = pi.dwProcessId, %command, "started a shell in a pseudo console");
    let control = Arc::new(Control {
        console: Mutex::new(Some(console)),
        process: Owned(pi.hProcess),
    });
    Ok(Pty {
        reader: Box::new(from_output.into_file()),
        writer: Box::new(to_input.into_file()),
        control,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// 和全屏 TUI 一样，在切换 stdin 到 raw 之前申请鼠标报告，再查询默认颜色。
    /// 只用 Node 的终端接口，不需要安装 pi。系统旧版 ConPTY 会吞掉这些序列。
    #[test]
    #[ignore = "run node ../scripts/fetch-conpty.mjs first"]
    fn bundled_conpty_forwards_tui_requests() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("windows/conpty");
        assert!(dir.join("conpty.dll").is_file());
        let node = find_in_path("node.exe").unwrap();
        let command = format!(
            r#""{}" -e "process.stdout.write('\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h');process.stdin.setRawMode(true);process.stdout.write('\x1b]10;?\x07\x1b]11;?\x07\x1b]4;2;?\x07\x1b[48;2;18;48;36m  ok  \x1b[49m')""#,
            node.display()
        );
        let Pty {
            mut reader,
            writer: _writer,
            control,
        } = spawn_command(TermSize::default(), &command, Some(&dir)).unwrap();
        let out = std::thread::spawn(move || {
            let mut text = String::new();
            reader.read_to_string(&mut text).unwrap();
            text
        });
        control.resize(TermSize { cols: 48, rows: 14 }).unwrap();
        assert_eq!(control.wait(), Some(0));
        let text = out.join().unwrap();
        for expected in [
            "\x1b[?1049h",
            "\x1b[?1003h",
            "\x1b[?1006h",
            "\x1b]10;?",
            "\x1b]11;?",
            "\x1b]4;2;?",
            "\x1b[48;2;18;48;36m  ok  ",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in {text:?}");
        }
    }

    /// 真的开一个 cmd：输入一条命令，输出里有它的结果；退出码对得上，之后读得到结尾
    #[test]
    fn runs_a_shell() {
        let comspec = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
        let pty = spawn(
            TermSize { cols: 80, rows: 25 },
            Some(&format!("\"{comspec}\" /Q")),
        )
        .unwrap();
        let Pty {
            mut reader,
            mut writer,
            control,
        } = pty;
        let out = std::thread::spawn(move || {
            let mut all = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                all.extend_from_slice(&buf[..n]);
            }
            String::from_utf8_lossy(&all).into_owned()
        });
        control
            .resize(TermSize {
                cols: 100,
                rows: 30,
            })
            .unwrap();
        writer
            .write_all(b"echo airhand-%COLORTERM%\r\nexit 7\r\n")
            .unwrap();
        assert_eq!(control.wait(), Some(7));
        let text = out.join().unwrap();
        assert!(text.contains("airhand-truecolor"), "{text}");
        // 已经退出了：结束它也没关系
        control.kill();
    }
}
