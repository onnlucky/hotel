// Terminal / TTY control for the native host: termios + ioctl on POSIX, Win32 Console API on Windows.

use crate::host::{Reply, TtyOp};

#[cfg(unix)]
pub fn execute(fd: std::os::fd::RawFd, op: &TtyOp) -> Reply {
    use std::sync::Mutex;

    static RAW_ORIG: Mutex<Option<(libc::c_int, libc::termios)>> = Mutex::new(None);
    static ECHO_ORIG: Mutex<Option<(libc::c_int, libc::termios)>> = Mutex::new(None);
    static ATEXIT_REGISTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    extern "C" fn restore_at_exit() {
        if let Ok(mut guard) = RAW_ORIG.lock() {
            if let Some((fd, orig)) = guard.take() {
                unsafe {
                    let flags = libc::fcntl(fd, libc::F_GETFL);
                    if flags >= 0 {
                        libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK);
                    }
                    libc::tcsetattr(fd, libc::TCSAFLUSH, &orig);
                }
            }
        }
    }

    let is_tty = || unsafe { libc::isatty(fd) != 0 };

    match op {
        TtyOp::IsTty => Reply::Bool(is_tty()),
        TtyOp::SetRaw => {
            if !is_tty() {
                return Reply::Bool(false);
            }
            let mut orig: libc::termios = unsafe { std::mem::zeroed() };
            if unsafe { libc::tcgetattr(fd, &mut orig) } == -1 {
                return Reply::Bool(false);
            }
            let mut raw = orig;
            raw.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
            raw.c_oflag &= !libc::OPOST;
            raw.c_cflag |= libc::CS8;
            raw.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;
            // (not TCSAFLUSH, that drops what was typed ahead)
            if unsafe { libc::tcsetattr(fd, libc::TCSADRAIN, &raw) } < 0 {
                return Reply::Bool(false);
            }
            let mut guard = RAW_ORIG.lock().unwrap();
            if guard.is_none() {
                *guard = Some((fd, orig));
                unsafe {
                    let flags = libc::fcntl(fd, libc::F_GETFL);
                    if flags >= 0 {
                        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                    }
                }
                if !ATEXIT_REGISTERED.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    unsafe { libc::atexit(restore_at_exit) };
                }
            }
            Reply::Bool(true)
        }
        TtyOp::Restore => {
            if !is_tty() {
                return Reply::Bool(false);
            }
            let mut guard = RAW_ORIG.lock().unwrap();
            if let Some((saved_fd, orig)) = *guard {
                if saved_fd == fd {
                    *guard = None;
                    unsafe {
                        let flags = libc::fcntl(fd, libc::F_GETFL);
                        if flags >= 0 {
                            libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK);
                        }
                        libc::tcsetattr(fd, libc::TCSADRAIN, &orig);
                    }
                }
            }
            Reply::Done
        }
        TtyOp::EchoOff => {
            if !is_tty() {
                return Reply::Bool(false);
            }
            let mut orig: libc::termios = unsafe { std::mem::zeroed() };
            if unsafe { libc::tcgetattr(fd, &mut orig) } == -1 {
                return Reply::Bool(false);
            }
            let mut noecho = orig;
            noecho.c_lflag &= !(libc::ECHO | libc::ECHOE | libc::ECHOK | libc::ECHONL);
            if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &noecho) } < 0 {
                return Reply::Bool(false);
            }
            *ECHO_ORIG.lock().unwrap() = Some((fd, orig));
            Reply::Bool(true)
        }
        TtyOp::EchoOn => {
            if !is_tty() {
                return Reply::Bool(false);
            }
            let mut guard = ECHO_ORIG.lock().unwrap();
            if let Some((saved_fd, orig)) = *guard {
                if saved_fd == fd {
                    *guard = None;
                    unsafe { libc::tcsetattr(fd, libc::TCSADRAIN, &orig) };
                }
            }
            Reply::Done
        }
        TtyOp::Size => {
            if !is_tty() {
                return Reply::Bool(false);
            }
            let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
            let r = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) };
            let (cols, rows) = if r == -1 || ws.ws_col == 0 || ws.ws_row == 0 {
                (80i64, 24i64)
            } else {
                (ws.ws_col as i64, ws.ws_row as i64)
            };
            Reply::TtySize { cols, rows }
        }
        TtyOp::Setup { rate, bytesize, .. } => {
            let baud = match *rate {
                1200 => libc::B1200,
                2400 => libc::B2400,
                4800 => libc::B4800,
                9600 => libc::B9600,
                19200 => libc::B19200,
                38400 => libc::B38400,
                57600 => libc::B57600,
                115200 => libc::B115200,
                _ => return Reply::Error("not a valid baud rate".into()),
            };
            let cs = match *bytesize {
                5 => libc::CS5,
                6 => libc::CS6,
                7 => libc::CS7,
                8 => libc::CS8,
                _ => return Reply::Error("not a valid byte size".into()),
            };
            let mut tty: libc::termios = unsafe { std::mem::zeroed() };
            tty.c_cflag = cs;
            unsafe {
                libc::cfsetospeed(&mut tty, baud);
                libc::cfsetispeed(&mut tty, baud);
            }
            tty.c_cc[libc::VMIN] = 0;
            tty.c_cc[libc::VTIME] = 0;
            let ok = unsafe { libc::tcsetattr(fd, libc::TCSANOW, &tty) } >= 0;
            Reply::Bool(ok)
        }
    }
}

#[cfg(windows)]
pub fn execute(handle: u64, op: &TtyOp) -> Reply {
    use std::io::IsTerminal;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::*;

    static RAW_ORIG: Mutex<Option<(u32, u32)>> = Mutex::new(None);
    static ECHO_ORIG: Mutex<Option<u32>> = Mutex::new(None);

    let is_tty = match handle {
        0 => std::io::stdin().is_terminal(),
        1 => std::io::stdout().is_terminal(),
        2 => std::io::stderr().is_terminal(),
        _ => false,
    };

    match op {
        TtyOp::IsTty => Reply::Bool(is_tty),
        TtyOp::SetRaw => {
            if !is_tty {
                return Reply::Bool(false);
            }
            unsafe {
                let hin = GetStdHandle(STD_INPUT_HANDLE);
                let hout = GetStdHandle(STD_OUTPUT_HANDLE);
                if hin == INVALID_HANDLE_VALUE || hout == INVALID_HANDLE_VALUE {
                    return Reply::Bool(false);
                }
                let (mut in_mode, mut out_mode) = (0u32, 0u32);
                if GetConsoleMode(hin, &mut in_mode) == 0 || GetConsoleMode(hout, &mut out_mode) == 0 {
                    return Reply::Bool(false);
                }
                let raw_in = (in_mode & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT))
                    | ENABLE_VIRTUAL_TERMINAL_INPUT;
                let raw_out = out_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
                if SetConsoleMode(hin, raw_in) == 0 {
                    return Reply::Bool(false);
                }
                let _ = SetConsoleMode(hout, raw_out);
                let mut guard = RAW_ORIG.lock().unwrap();
                if guard.is_none() {
                    *guard = Some((in_mode, out_mode));
                }
                Reply::Bool(true)
            }
        }
        TtyOp::Restore => {
            if !is_tty {
                return Reply::Bool(false);
            }
            if let Some((in_mode, out_mode)) = RAW_ORIG.lock().unwrap().take() {
                unsafe {
                    let _ = SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), in_mode);
                    let _ = SetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), out_mode);
                }
            }
            Reply::Done
        }
        TtyOp::EchoOff => {
            if !is_tty {
                return Reply::Bool(false);
            }
            unsafe {
                let hin = GetStdHandle(STD_INPUT_HANDLE);
                let mut mode = 0u32;
                if GetConsoleMode(hin, &mut mode) == 0 {
                    return Reply::Bool(false);
                }
                if SetConsoleMode(hin, mode & !ENABLE_ECHO_INPUT) == 0 {
                    return Reply::Bool(false);
                }
                *ECHO_ORIG.lock().unwrap() = Some(mode);
                Reply::Bool(true)
            }
        }
        TtyOp::EchoOn => {
            if !is_tty {
                return Reply::Bool(false);
            }
            if let Some(mode) = ECHO_ORIG.lock().unwrap().take() {
                unsafe {
                    let _ = SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), mode);
                }
            }
            Reply::Done
        }
        TtyOp::Size => {
            if !is_tty {
                return Reply::Bool(false);
            }
            unsafe {
                let hout = GetStdHandle(STD_OUTPUT_HANDLE);
                let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
                if GetConsoleScreenBufferInfo(hout, &mut info) == 0 {
                    return Reply::TtySize { cols: 80, rows: 24 };
                }
                let cols = (info.srWindow.Right - info.srWindow.Left + 1).max(1) as i64;
                let rows = (info.srWindow.Bottom - info.srWindow.Top + 1).max(1) as i64;
                Reply::TtySize { cols, rows }
            }
        }
        TtyOp::Setup { .. } => Reply::Unsupported,
    }
}

#[cfg(not(any(unix, windows)))]
pub fn execute(_handle: u64, _op: &TtyOp) -> Reply {
    Reply::Unsupported
}
