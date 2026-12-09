//! Красная точка ThinkPad: работу делает `reddot\LedDot.exe` (драйвер грузит он, не OledOff);
//! автозапуск - задача Планировщика «ThinkPad Red Dot Off» (как у LedDotGui), меняется через schtasks с повышением.

use crate::w;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

pub const TASK_NAME: &str = "ThinkPad Red Dot Off";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TaskState {
    /// Запуск при старте Windows и входе (boot + logon).
    pub start: bool,
    /// Запуск после сна.
    pub wake: bool,
}

#[derive(Clone, Copy)]
pub enum Led {
    Off,
    On,
    Blink,
}

impl Led {
    /// Аргумент, который разбирает LedDot.exe.
    pub fn arg(self) -> &'static str {
        match self {
            Led::Off => "off",
            Led::On => "on",
            Led::Blink => "blink",
        }
    }
}

pub const WAKE_TRIGGER: &str = "<EventTrigger><Enabled>true</Enabled><Subscription>&lt;QueryList&gt;&lt;Query Id=\"0\" Path=\"System\"&gt;\
&lt;Select Path=\"System\"&gt;*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=107 or EventID=507)]]&lt;/Select&gt;\
&lt;Select Path=\"System\"&gt;*[System[Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and (EventID=1)]]&lt;/Select&gt;\
&lt;/Query&gt;&lt;/QueryList&gt;</Subscription></EventTrigger>";

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// XML задачи: те же триггеры и настройки, что у LedDotGui; действие - `exe off`.
pub fn build_task_xml(st: TaskState, sid: &str, exe: &str, dir: &str) -> String {
    let mut trig = String::new();
    if st.start {
        trig.push_str("<BootTrigger><Enabled>true</Enabled></BootTrigger>");
        trig.push_str("<LogonTrigger><Enabled>true</Enabled></LogonTrigger>");
    }
    if st.wake {
        trig.push_str(WAKE_TRIGGER);
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.3\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <RegistrationInfo><Description>Turns off the ThinkPad lid red dot LED.</Description></RegistrationInfo>\r\n\
  <Triggers>{trig}</Triggers>\r\n\
  <Principals><Principal id=\"Author\"><UserId>{sid}</UserId><LogonType>S4U</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>\r\n\
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\
<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>true</StartWhenAvailable><AllowHardTerminate>true</AllowHardTerminate>\
<Enabled>true</Enabled><ExecutionTimeLimit>PT1M</ExecutionTimeLimit></Settings>\r\n\
  <Actions Context=\"Author\"><Exec><Command>{}</Command><Arguments>off</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions>\r\n\
</Task>\r\n",
        xml_escape(exe),
        xml_escape(dir),
    )
}

/// Состояние галочек по XML существующей задачи (как у LedDotGui).
pub fn parse_task_state(xml: &str) -> TaskState {
    TaskState {
        start: xml.contains("<BootTrigger") || xml.contains("<LogonTrigger"),
        wake: xml.contains("Power-Troubleshooter") || xml.contains("Kernel-Power"),
    }
}

/// Вывод schtasks: UTF-16 с BOM, если есть BOM, иначе байты консоли (триггеры - чистый ASCII).
pub fn decode_output(b: &[u8]) -> String {
    if b.starts_with(&[0xff, 0xfe]) {
        let u: Vec<u16> = b[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(b).into_owned()
    }
}

/// UTF-16 LE с BOM: кодировка, заявленная в заголовке XML.
pub fn xml_file_bytes(xml: &str) -> Vec<u8> {
    let mut v = vec![0xff, 0xfe];
    for u in xml.encode_utf16() {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v
}

/// `reddot\LedDot.exe` рядом с exe; нет файла - группы красной точки в окне нет.
pub fn led_exe() -> Option<PathBuf> {
    let p = crate::side_file("reddot").join("LedDot.exe");
    p.is_file().then_some(p)
}

pub fn schtasks_exe() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{root}\System32\schtasks.exe")
}

/// Запуск с запросом повышения (`runas`), скрытое окно. Ошибка - код Windows (1223: отказ в UAC).
/// `keep` - вернуть дескриптор процесса (закрыть должен вызывающий), иначе нулевой.
fn run_elevated(file: &str, params: &str, dir: Option<&str>, keep: bool) -> Result<HANDLE, u32> {
    let verb = w("runas");
    let file = w(file);
    let params = w(params);
    let dir = dir.map(w);
    unsafe {
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOASYNC | if keep { SEE_MASK_NOCLOSEPROCESS } else { 0 };
        sei.lpVerb = verb.as_ptr();
        sei.lpFile = file.as_ptr();
        sei.lpParameters = params.as_ptr();
        sei.lpDirectory = dir.as_ref().map_or(null(), |d| d.as_ptr());
        sei.nShow = SW_HIDE;
        if ShellExecuteExW(&mut sei) == 0 {
            return Err(GetLastError());
        }
        Ok(sei.hProcess)
    }
}

/// Кнопки «Погасить / Включить / Мигание»: LedDot.exe с повышением.
pub fn send_led(exe: &std::path::Path, led: Led) -> Result<(), u32> {
    let dir = exe.parent().map(|d| d.display().to_string());
    run_elevated(&exe.display().to_string(), led.arg(), dir.as_deref(), false).map(|_| ())
}

/// SID текущего пользователя (владелец задачи, как у LedDotGui).
pub fn user_sid() -> Option<String> {
    unsafe {
        let mut tok: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return None;
        }
        let mut len = 0u32;
        GetTokenInformation(tok, TokenUser, null_mut(), 0, &mut len);
        // u64: TOKEN_USER содержит указатель, нужно выравнивание 8
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        let ok = GetTokenInformation(tok, TokenUser, buf.as_mut_ptr() as *mut _, len, &mut len);
        CloseHandle(tok);
        if ok == 0 {
            return None;
        }
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s: *mut u16 = null_mut();
        if ConvertSidToStringSidW(tu.User.Sid, &mut s) == 0 || s.is_null() {
            return None;
        }
        let mut n = 0;
        while *s.add(n) != 0 {
            n += 1;
        }
        let r = String::from_utf16_lossy(std::slice::from_raw_parts(s, n));
        LocalFree(s as *mut _);
        Some(r)
    }
}

/// Стандартный вывод консольной программы без окна (анонимный канал, std::process не нужен).
/// Канал читается по мере вывода; не уложилась в 5 с (чтение и завершение вместе) или код возврата не 0 - None.
pub fn run_capture(cmdline: &str) -> Option<Vec<u8>> {
    unsafe {
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        let (mut rd, mut wr): (HANDLE, HANDLE) = (null_mut(), null_mut());
        if CreatePipe(&mut rd, &mut wr, &sa, 0) == 0 {
            return None;
        }
        SetHandleInformation(rd, HANDLE_FLAG_INHERIT, 0);
        let mut si: STARTUPINFOW = zeroed();
        si.cb = size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdOutput = wr;
        let mut pi: PROCESS_INFORMATION = zeroed();
        let mut cmd = w(cmdline);
        let ok = CreateProcessW(
            null(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_NO_WINDOW,
            null(),
            null(),
            &si,
            &mut pi,
        );
        // своя копия пишущего конца закрыта: чтение кончится, когда процесс закроет свою
        CloseHandle(wr);
        if ok == 0 {
            CloseHandle(rd);
            return None;
        }
        CloseHandle(pi.hThread);
        let deadline = GetTickCount64() + 5000;
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let mut avail = 0u32;
            // ошибка (канал закрыт процессом и пуст) - вывод прочитан целиком
            if PeekNamedPipe(rd, null_mut(), 0, null_mut(), &mut avail, null_mut()) == 0 {
                break;
            }
            if avail > 0 {
                let mut n = 0u32;
                let want = avail.min(buf.len() as u32);
                if ReadFile(rd, buf.as_mut_ptr(), want, &mut n, null_mut()) == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n as usize]);
            } else if GetTickCount64() >= deadline {
                break;
            } else {
                Sleep(10);
            }
        }
        CloseHandle(rd);
        // канал закрыт - процессу дать на выход не меньше секунды, даже если лимит почти вышел
        let left = deadline.saturating_sub(GetTickCount64()).max(1000) as u32;
        let mut code = 1u32;
        if WaitForSingleObject(pi.hProcess, left) == WAIT_OBJECT_0 {
            GetExitCodeProcess(pi.hProcess, &mut code);
        } else {
            TerminateProcess(pi.hProcess, 1);
        }
        CloseHandle(pi.hProcess);
        (code == 0).then_some(out)
    }
}

/// Текущая задача без повышения: `schtasks /Query /XML`. Нет задачи - обе галочки сняты.
pub fn query_state() -> TaskState {
    match run_capture(&format!(
        "\"{}\" /Query /TN \"{TASK_NAME}\" /XML",
        schtasks_exe()
    )) {
        Some(out) => parse_task_state(&decode_output(&out)),
        None => TaskState::default(),
    }
}

/// Запущенное с повышением изменение задачи: по завершении процесса временный XML удаляется.
pub struct Pending {
    proc: HANDLE,
    xml: Option<PathBuf>,
    pub want: TaskState,
}

impl Pending {
    pub fn done(&self) -> bool {
        unsafe { WaitForSingleObject(self.proc, 0) != WAIT_TIMEOUT }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        // окно закрыто раньше, чем schtasks закончил: подождать, чтобы не удалить XML из-под них
        unsafe {
            WaitForSingleObject(self.proc, 5000);
            CloseHandle(self.proc);
        }
        if let Some(p) = &self.xml {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Создать/заменить задачу под нужные галочки (обе сняты - удалить). Одно повышение на действие.
pub fn start_change(want: TaskState, exe: &std::path::Path) -> Result<Pending, u32> {
    let (params, xml) = if !want.start && !want.wake {
        (format!("/Delete /TN \"{TASK_NAME}\" /F"), None)
    } else {
        let sid = user_sid().ok_or(ERROR_ACCESS_DENIED)?;
        let dir = exe
            .parent()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        let text = build_task_xml(want, &sid, &exe.display().to_string(), &dir);
        let pid = unsafe { GetCurrentProcessId() };
        let path = std::env::temp_dir().join(format!("OledOff_reddot_{pid}.xml"));
        std::fs::write(&path, xml_file_bytes(&text)).map_err(|_| ERROR_WRITE_FAULT)?;
        (
            format!("/Create /TN \"{TASK_NAME}\" /XML \"{}\" /F", path.display()),
            Some(path),
        )
    };
    match run_elevated(&schtasks_exe(), &params, None, true) {
        Ok(proc) => Ok(Pending { proc, xml, want }),
        Err(e) => {
            if let Some(p) = xml {
                let _ = std::fs::remove_file(p);
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Apps\OLED\dist\reddot\LedDot.exe";
    const DIR: &str = r"C:\Apps\OLED\dist\reddot";
    const SID: &str = "S-1-5-21-1-2-3-1001";

    fn st(start: bool, wake: bool) -> TaskState {
        TaskState { start, wake }
    }

    #[test]
    fn task_xml_for_all_combinations() {
        for (s, wk) in [(true, false), (false, true), (true, true)] {
            let x = build_task_xml(st(s, wk), SID, EXE, DIR);
            assert_eq!(x.contains("<BootTrigger>"), s);
            assert_eq!(x.contains("<LogonTrigger>"), s);
            assert_eq!(x.contains("<EventTrigger>"), wk);
            assert!(x.contains(&format!(
                "<Command>{EXE}</Command><Arguments>off</Arguments>"
            )));
            assert!(x.contains(&format!("<WorkingDirectory>{DIR}</WorkingDirectory>")));
            assert!(x.contains(&format!("<UserId>{SID}</UserId><LogonType>S4U</LogonType>")));
            assert!(x.contains("<RunLevel>HighestAvailable</RunLevel>"));
            assert_eq!(x.matches("<Triggers>").count(), 1);
            assert_eq!(parse_task_state(&x), st(s, wk));
        }
    }

    #[test]
    fn task_xml_escapes_path() {
        let x = build_task_xml(
            st(true, false),
            SID,
            r"C:\A&B <x>\LedDot.exe",
            r"C:\A&B <x>",
        );
        assert!(x.contains(r"<Command>C:\A&amp;B &lt;x&gt;\LedDot.exe</Command>"));
        assert!(!x.contains("A&B"));
        assert_eq!(xml_escape("a&b<c>d"), "a&amp;b&lt;c&gt;d");
    }

    #[test]
    fn task_file_is_utf16_with_bom() {
        let b = xml_file_bytes("<a>я</a>");
        assert_eq!(&b[..2], &[0xff, 0xfe]);
        assert_eq!(decode_output(&b), "<a>я</a>");
        assert_eq!(decode_output(b"<a/>"), "<a/>");
    }

    #[test]
    fn task_state_from_xml() {
        assert_eq!(parse_task_state(""), st(false, false));
        assert_eq!(
            parse_task_state("<Triggers><BootTrigger/></Triggers>"),
            st(true, false)
        );
        assert_eq!(
            parse_task_state("<Triggers><LogonTrigger/></Triggers>"),
            st(true, false)
        );
        // задача старой установки: только после сна
        let old = "<EventTrigger><Subscription>Microsoft-Windows-Power-Troubleshooter</Subscription></EventTrigger>";
        assert_eq!(parse_task_state(old), st(false, true));
    }
}
