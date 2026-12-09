//! Значки рабочего стола: список SysListView32 внутри SHELLDLL_DefView (под Progman или WorkerW).
//! Прячется и показывается через ShowWindowAsync (окно Explorer, ждать его не нужно).
//! Невидимый список при включённых в Windows значках считается спрятанным нами (в том числе
//! прошлым запуском, завершённым принудительно).

use super::*;

const ADVANCED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
/// Список не найден (Explorer ещё не запущен или перезапускается): искать не чаще раза в 2 с.
const SEARCH_EVERY_MS: u64 = 2000;

pub struct Icons {
    list: HWND,
    last_search: Option<u64>,
    last_use: u64,
}

impl Icons {
    pub fn new() -> Icons {
        Icons {
            list: null_mut(),
            last_search: None,
            last_use: 0,
        }
    }
}

/// Значки выключены в самой Windows (рабочий стол → Вид → «Отображать значки»): тогда их не трогаем.
fn hidden_by_windows() -> bool {
    let mut v = 0u32;
    let mut n = size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w(ADVANCED_KEY).as_ptr(),
            w("HideIcons").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut v as *mut u32 as *mut _,
            &mut n,
        ) == 0
            && v == 1
    }
}

unsafe extern "system" fn find_cb(h: HWND, lp: LPARAM) -> windows_sys::core::BOOL {
    if !is_desktop_root(&window_class(h)) {
        return 1;
    }
    let view = FindWindowExW(h, null_mut(), w("SHELLDLL_DefView").as_ptr(), null());
    if view.is_null() {
        return 1;
    }
    *(lp as *mut HWND) = FindWindowExW(view, null_mut(), w("SysListView32").as_ptr(), null());
    0
}

/// Список значков; после перезапуска Explorer старый HWND недействителен - ищется заново.
fn list(st: &mut State) -> HWND {
    unsafe {
        if !st.dk.list.is_null() && IsWindow(st.dk.list) != 0 {
            return st.dk.list;
        }
        let now = now_ms();
        if st
            .dk
            .last_search
            .is_some_and(|t| now.saturating_sub(t) < SEARCH_EVERY_MS)
        {
            return null_mut();
        }
        st.dk.last_search = Some(now);
        let mut h: HWND = null_mut();
        EnumWindows(Some(find_cb), &mut h as *mut HWND as LPARAM);
        st.dk.list = h;
    }
    st.dk.list
}

fn root_is_desktop(h: HWND) -> bool {
    !h.is_null() && is_desktop_root(&window_class(unsafe { GetAncestor(h, GA_ROOT) }))
}

/// Со столом работают: мышь над ним, он активен, у его потока открыто меню или идёт
/// переименование значка (фокус или каретка в дочернем окне списка - поле ввода имени).
fn in_use(list: HWND) -> bool {
    unsafe {
        let mut p: POINT = zeroed();
        let cursor = GetCursorPos(&mut p) != 0 && root_is_desktop(WindowFromPoint(p));
        let fg = root_is_desktop(GetForegroundWindow());
        let mut gi: GUITHREADINFO = zeroed();
        gi.cbSize = size_of::<GUITHREADINFO>() as u32;
        // Только дочернее окно списка (поле переименования). Фокус на самом списке стоит всё
        // время, пока рабочий стол активен (после Win+D), и работой со столом не считается:
        // иначе при простое значки не прятались бы никогда.
        let inside = |h: HWND| !h.is_null() && h != list && IsChild(list, h) != 0;
        let menu_or_edit = GetGUIThreadInfo(GetWindowThreadProcessId(list, null_mut()), &mut gi)
            != 0
            && (gi.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE) != 0
                || inside(gi.hwndFocus)
                || inside(gi.hwndCaret));
        desktop_in_use(cursor, fg, menu_or_edit, crate::idle_ms())
    }
}

fn button_held() -> bool {
    unsafe {
        (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RBUTTON as i32) as u16 & 0x8000) != 0
    }
}

pub fn tick(st: &mut State, now: u64) {
    if !st.cfg.desktop_icons_hide || st.closing {
        return;
    }
    let l = list(st);
    if l.is_null() {
        return;
    }
    let shown = unsafe { IsWindowVisible(l) } != 0;
    let held = button_held();
    if in_use(l) || (held && shown) {
        st.dk.last_use = now;
    }
    let want = icons_visible(true, false, held, shown, now, st.dk.last_use);
    if want == shown || hidden_by_windows() {
        return;
    }
    unsafe { ShowWindowAsync(l, if want { SW_SHOWNA } else { SW_HIDE }) };
}

/// Вернуть значки (функция выключена, выход, конец сеанса, старт с выключенной функцией):
/// невидимый список показать, если значки не выключены в самой Windows.
pub fn restore(st: &mut State) {
    let l = list(st);
    if !l.is_null() && unsafe { IsWindowVisible(l) } == 0 && !hidden_by_windows() {
        unsafe { ShowWindowAsync(l, SW_SHOWNA) };
    }
}
