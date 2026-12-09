//! Автозапуск: задача Планировщика без повышения (вход, разблокировка, выход из сна) запускает
//! `OledOff.exe --ensure` - упавшая или снятая программа возвращается, работающая не трогается.
//! Задача не создалась - прежний способ: значение в HKCU\...\Run (тоже с `--ensure`).

use crate::reddot::{
    decode_output, run_capture, schtasks_exe, user_sid, xml_escape, xml_file_bytes,
};
use crate::w;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU8, Ordering};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Автозапуск включён: 0 - ещё не определяли, 1 - нет, 2 - да. Определяется один раз
/// (schtasks), дальше обновляется своими изменениями.
static ON: AtomicU8 = AtomicU8::new(0);

fn remember(on: bool) -> bool {
    ON.store(1 + on as u8, Ordering::Relaxed);
    on
}

/// Те же события выхода из сна, что у задачи красной точки (`reddot::WAKE_TRIGGER`).
const WAKE_TRIGGER: &str = crate::reddot::WAKE_TRIGGER;

/// Имя задачи и значения Run: у именованного экземпляра (`--instance=T`) - с суффиксом,
/// чтобы тестовый экземпляр не трогал автозапуск основного.
pub fn entry_name(instance: &str) -> String {
    if instance.is_empty() {
        "OledOff".into()
    } else {
        format!("OledOff-{instance}")
    }
}

/// Аргументы запуска из автозапуска.
pub fn ensure_args(instance: &str) -> String {
    if instance.is_empty() {
        "--ensure".into()
    } else {
        format!("--ensure --instance={instance}")
    }
}

/// Значение Run: путь в кавычках (пробелы, кириллица) и аргументы.
pub fn run_value(exe: &str, instance: &str) -> String {
    format!("\"{exe}\" {}", ensure_args(instance))
}

/// Метка пути программы для `<Description>`: вывод `schtasks /Query` идёт в кодировке OEM,
/// путь с символами вне неё приходит искажённым, а метка - только ASCII.
/// FNV-1a от пути в нижнем регистре.
pub fn path_mark(exe: &str) -> String {
    let h = exe
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
        });
    format!("path:{h:016x}")
}

/// XML задачи: вход и разблокировка этого пользователя, выход из сна; права обычные
/// (InteractiveToken, LeastPrivilege) - создаётся без UAC. PT0S - без ограничения времени
/// (по умолчанию Планировщик снял бы программу через 72 часа), IgnoreNew - второй экземпляр
/// задача не запускает, приоритет 4 - обычный (по умолчанию 7 - ниже обычного).
pub fn build_task_xml(sid: &str, exe: &str, dir: &str, instance: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.3\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <RegistrationInfo><Description>Starts OledOff (or does nothing if it is running). {}</Description></RegistrationInfo>\r\n\
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger>\
<SessionStateChangeTrigger><Enabled>true</Enabled><StateChange>SessionUnlock</StateChange><UserId>{sid}</UserId></SessionStateChangeTrigger>\
{WAKE_TRIGGER}</Triggers>\r\n\
  <Principals><Principal id=\"Author\"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\r\n\
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\
<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>true</StartWhenAvailable><Hidden>false</Hidden>\
<Enabled>true</Enabled><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>\r\n\
  <Actions Context=\"Author\"><Exec><Command>{}</Command><Arguments>{}</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions>\r\n\
</Task>\r\n",
        path_mark(exe),
        xml_escape(exe),
        xml_escape(&ensure_args(instance)),
        xml_escape(dir),
    )
}

fn exe() -> String {
    crate::exe_path().display().to_string()
}

fn schtasks(args: &str) -> Option<Vec<u8>> {
    run_capture(&format!("\"{}\" {args}", schtasks_exe()))
}

fn query_task(instance: &str) -> Option<String> {
    schtasks(&format!("/Query /TN \"{}\" /XML", entry_name(instance))).map(|b| decode_output(&b))
}

/// Значение Run этого экземпляра (None - нет).
fn run_get(instance: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w(RUN_KEY).as_ptr(),
            w(&entry_name(instance)).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        )
    };
    if r != 0 {
        return None;
    }
    let n = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// Записать значение Run (None - удалить).
pub fn set_run(instance: &str, value: Option<&str>) {
    let name = w(&entry_name(instance));
    unsafe {
        match value {
            Some(v) => {
                let v = w(v);
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    w(RUN_KEY).as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    v.as_ptr() as *const _,
                    (v.len() * 2) as u32,
                );
            }
            None => {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, w(RUN_KEY).as_ptr(), name.as_ptr());
            }
        }
    }
}

/// Создать или заменить задачу без повышения; удалось - true.
fn create_task(instance: &str) -> bool {
    let Some(sid) = user_sid() else { return false };
    let exe = exe();
    let dir = crate::exe_path()
        .parent()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let pid = unsafe { GetCurrentProcessId() };
    let path = std::env::temp_dir().join(format!("OledOff_autostart_{pid}.xml"));
    if std::fs::write(
        &path,
        xml_file_bytes(&build_task_xml(&sid, &exe, &dir, instance)),
    )
    .is_err()
    {
        return false;
    }
    let ok = schtasks(&format!(
        "/Create /TN \"{}\" /XML \"{}\" /F",
        entry_name(instance),
        path.display()
    ))
    .is_some();
    let _ = std::fs::remove_file(&path);
    ok
}

/// Автозапуск включён: есть задача или значение Run (в том числе старое, без `--ensure`).
/// Первый вызов запускает schtasks - вызывать вне `with`; дальше - запомненное значение.
pub fn enabled(instance: &str) -> bool {
    match ON.load(Ordering::Relaxed) {
        0 => remember(run_get(instance).is_some() || query_task(instance).is_some()),
        v => v == 2,
    }
}

/// То же при открытии окна настроек (вне `with`, запускает schtasks); задача или значение Run
/// указывают на другой путь (программу перенесли) - пересоздать молча. Работающий экземпляр
/// Планировщик при `/Create /F` не снимает (замер в HARDENING.md).
pub fn check(instance: &str) -> bool {
    let now = exe();
    let on = match query_task(instance) {
        Some(xml) => {
            if !xml.contains(&path_mark(&now)) {
                create_task(instance);
            }
            true
        }
        None => match run_get(instance) {
            Some(v) => {
                let want = run_value(&now, instance);
                if !v.eq_ignore_ascii_case(&want) {
                    set_run(instance, Some(&want));
                }
                true
            }
            None => false,
        },
    };
    remember(on)
}

/// Пометка «вышли через меню»: непостоянный ключ (исчезает при выходе из системы), пока он есть,
/// запуск с `--ensure` (задача при разблокировке или после сна) ничего не делает.
fn session_key(instance: &str) -> Vec<u16> {
    let suffix = if instance.is_empty() {
        String::new()
    } else {
        format!("-{instance}")
    };
    w(&format!(r"Software\OledOff\Session{suffix}"))
}

pub fn mark_exit(instance: &str) {
    let mut h: HKEY = null_mut();
    unsafe {
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            session_key(instance).as_ptr(),
            0,
            null_mut(),
            REG_OPTION_VOLATILE,
            KEY_WRITE,
            null_mut(),
            &mut h,
            null_mut(),
        ) == 0
        {
            RegCloseKey(h);
        }
    }
}

pub fn exit_marked(instance: &str) -> bool {
    let mut h: HKEY = null_mut();
    unsafe {
        let ok = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            session_key(instance).as_ptr(),
            0,
            KEY_READ,
            &mut h,
        ) == 0;
        if ok {
            RegCloseKey(h);
        }
        ok
    }
}

/// Обычный запуск (не из автозапуска) снимает пометку.
pub fn clear_exit(instance: &str) {
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, session_key(instance).as_ptr()) };
}

/// Включить: задача; не создалась - значение Run с `--ensure`, без запроса UAC.
/// Выключить: удалить и задачу, и значение Run.
pub fn set(instance: &str, on: bool) {
    remember(on);
    if on {
        if create_task(instance) {
            set_run(instance, None);
        } else {
            set_run(instance, Some(&run_value(&exe(), instance)));
        }
    } else {
        schtasks(&format!("/Delete /TN \"{}\" /F", entry_name(instance)));
        set_run(instance, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "S-1-5-21-1-2-3-1001";
    const EXE: &str = r"C:\Program Files\Утилиты & Co\OledOff.exe";
    const DIR: &str = r"C:\Program Files\Утилиты & Co";

    #[test]
    fn names_and_args() {
        assert_eq!(entry_name(""), "OledOff");
        assert_eq!(entry_name("T"), "OledOff-T");
        assert_eq!(ensure_args(""), "--ensure");
        assert_eq!(ensure_args("T"), "--ensure --instance=T");
        assert_eq!(
            run_value(EXE, ""),
            "\"C:\\Program Files\\Утилиты & Co\\OledOff.exe\" --ensure"
        );
        assert_eq!(
            run_value(EXE, "T"),
            format!("\"{EXE}\" --ensure --instance=T")
        );
    }

    #[test]
    fn task_xml() {
        let x = build_task_xml(SID, EXE, DIR, "");
        assert!(x.contains(&format!(
            "<LogonTrigger><Enabled>true</Enabled><UserId>{SID}</UserId></LogonTrigger>"
        )));
        assert!(x.contains("<StateChange>SessionUnlock</StateChange>"));
        assert!(x.contains("Microsoft-Windows-Power-Troubleshooter"));
        assert!(x.contains("Kernel-Power"));
        assert!(x.contains(
            "<LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel>"
        ));
        assert!(x.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
        assert!(x.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(x.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(x.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(x.contains("<StartWhenAvailable>true</StartWhenAvailable>"));
        assert!(x.contains("<Hidden>false</Hidden>"));
        assert!(!x.contains("<IdleSettings>") && !x.contains("RunOnlyIfNetworkAvailable"));
        assert!(x.contains("<Arguments>--ensure</Arguments>"));
        assert!(x.contains(r"<Command>C:\Program Files\Утилиты &amp; Co\OledOff.exe</Command>"));
        assert!(!x.contains("& Co"));
        assert_eq!(x.matches("<Triggers>").count(), 1);
        assert!(build_task_xml(SID, EXE, DIR, "T")
            .contains("<Arguments>--ensure --instance=T</Arguments>"));
    }

    #[test]
    fn path_mark_in_xml() {
        let m = path_mark(EXE);
        assert!(m.starts_with("path:") && m.len() == 21 && m.is_ascii());
        assert_eq!(m, path_mark(&EXE.to_uppercase()));
        assert_ne!(m, path_mark(r"C:\Program Files\Утилиты & Co\OledOff2.exe"));
        let x = build_task_xml(SID, EXE, DIR, "");
        assert!(x.contains(&format!("is running). {m}</Description>")));
        assert!(!build_task_xml(SID, r"D:\x.exe", DIR, "").contains(&m));
    }
}
