//! Слой-затемнение панели задач: чёрное окно по прямоугольнику Shell_TrayWnd.

use super::*;
use std::ffi::c_void;
use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

const FADE_OUT_MS: u32 = 120;
const FADE_IN_MS: u32 = 250;

pub struct Taskbar {
    pub hwnd: HWND,
    visible: bool,
    alpha: u8,
    goal: u8,
    fade: Option<Fade>,
    last_hover: u64,
    rect: RECT,
    /// Вид панели, установленный сейчас (ACCENT_POLICY на Shell_TrayWnd).
    look: TbLook,
    /// Кнопка «Свернуть все окна» в углу скрыта нами.
    peek_hidden: bool,
    desktop_empty: bool,
    last_enum: u64,
    /// До какого момента вид переустанавливается часто (после смены активного окна).
    burst_until: u64,
    /// Активное окно - оболочка (Пуск, поиск, флайаут, Task View).
    fg_shell: bool,
    swca: Option<SwcaFn>,
}

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    color: u32,
    anim: u32,
}

#[repr(C)]
struct CompAttr {
    attr: u32,
    data: *mut c_void,
    size: usize,
}

type SwcaFn = unsafe extern "system" fn(HWND, *mut CompAttr) -> i32;

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_GRADIENT: u32 = 1;
const ACCENT_TRANSPARENT: u32 = 2;
const ACCENT_ACRYLIC: u32 = 4;
const LOOK_SCAN_MS: u64 = 300;
const LOOK_BURST_MS: u64 = 400;

impl Taskbar {
    pub fn new() -> Taskbar {
        Taskbar {
            hwnd: null_mut(),
            visible: false,
            alpha: 0,
            goal: 0,
            fade: None,
            last_hover: 0,
            rect: unsafe { zeroed() },
            look: TbLook::Normal,
            peek_hidden: false,
            desktop_empty: false,
            last_enum: 0,
            burst_until: 0,
            fg_shell: false,
            swca: unsafe {
                let m = GetModuleHandleW(w("user32.dll").as_ptr());
                GetProcAddress(m, c"SetWindowCompositionAttribute".as_ptr() as *const u8)
                    .map(|f| std::mem::transmute::<_, SwcaFn>(f))
            },
        }
    }
}

fn look_active(st: &State) -> bool {
    st.cfg.taskbar_look_windows != TbLook::Normal || st.cfg.taskbar_look_desktop != TbLook::Normal
}

fn layer_wanted(st: &State) -> bool {
    st.cfg.taskbar_dim && st.display_on && !st.paused
}

/// Включить или выключить слой затемнения, вид панели и значки стола с общим таймером 150 мс по текущему состоянию.
/// При выключенном мониторе таймер стоит, а вид панели, полоска и значки остаются как есть.
pub fn sync(st: &mut State) {
    if st.closing {
        return;
    }
    let layer = layer_wanted(st);
    unsafe {
        if layer {
            if st.tb.hwnd.is_null() {
                st.tb.hwnd = CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TRANSPARENT
                        | WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE,
                    w("OledOffTaskbar").as_ptr(),
                    null(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                );
                if !st.tb.hwnd.is_null() {
                    SetLayeredWindowAttributes(st.tb.hwnd, 0, 0, LWA_ALPHA);
                }
            }
        } else {
            KillTimer(st.hwnd, T_TBFADE);
            st.tb.fade = None;
            st.tb.goal = 0;
            apply(st, 0);
        }
        if tb_tick_needed(&st.cfg, st.display_on, st.paused) {
            SetTimer(st.hwnd, T_TB, TB_TICK_MS as u32, None);
            if tb_work_needed(&st.cfg, st.display_on, st.paused) {
                tick(st);
            }
        } else {
            KillTimer(st.hwnd, T_TB);
            KillTimer(st.hwnd, T_TBFAST);
        }
    }
    if !look_active(st) {
        restore_accent(st);
    }
    if !st.cfg.taskbar_hide_peek && st.tb.peek_hidden {
        restore_peek();
        st.tb.peek_hidden = false;
    }
    if !st.cfg.desktop_icons_hide {
        icons::restore(st);
    }
}

/// Старт без своего вида панели: снять вид, оставленный принудительно завершённым прошлым запуском.
pub fn heal(st: &mut State) {
    if !look_active(st) {
        // что осталось на панели, неизвестно: снять в любом случае
        st.tb.look = TbLook::Black;
        restore_accent(st);
    }
    // полоску мог оставить скрытой или схлопнутой прошлый запуск: проверить один раз
    if !st.cfg.taskbar_hide_peek {
        restore_peek();
    }
}

/// Смена активного окна (открыли или закрыли «Пуск»): вид и слой - сразу, не ждать тика.
/// Explorer сбрасывает вид ещё раз через 30-90 мс после закрытия «Пуска» (замер в HARDENING.md),
/// поэтому, если прежнее или новое активное окно - оболочка, вид дополнительно переустанавливается
/// каждые 16 мс в течение 400 мс (уже идущий период не продлевается).
pub fn foreground(st: &mut State, fg: HWND) {
    let shell = !fg.is_null() && is_shell_open(&window_class(fg));
    let was_shell = std::mem::replace(&mut st.tb.fg_shell, shell);
    if st.closing || !tb_work_needed(&st.cfg, st.display_on, st.paused) {
        return;
    }
    tick(st);
    let now = now_ms();
    if look_active(st) && (shell || was_shell) && now >= st.tb.burst_until {
        st.tb.burst_until = now + LOOK_BURST_MS;
        unsafe { SetTimer(st.hwnd, T_TBFAST, 16, None) };
    }
}

pub fn burst_tick(st: &mut State) {
    let now = now_ms();
    if now >= st.tb.burst_until || !st.display_on || st.closing {
        unsafe { KillTimer(st.hwnd, T_TBFAST) };
        return;
    }
    look_tick(st, now);
}

/// Вернуть панель, полоску и значки в исходный вид; слой убрать. Повторный вызов ничего не делает.
pub fn destroy(st: &mut State) {
    unsafe {
        KillTimer(st.hwnd, T_TB);
        KillTimer(st.hwnd, T_TBFAST);
    }
    restore_accent(st);
    if st.tb.peek_hidden {
        restore_peek();
        st.tb.peek_hidden = false;
    }
    icons::restore(st);
    if !st.tb.hwnd.is_null() {
        unsafe { DestroyWindow(st.tb.hwnd) };
        st.tb.hwnd = null_mut();
    }
}

fn tray_rect(st: &State) -> Option<RECT> {
    unsafe {
        let h = FindWindowW(w("Shell_TrayWnd").as_ptr(), null());
        if h.is_null() || IsWindowVisible(h) == 0 {
            return None;
        }
        let mut r: RECT = zeroed();
        if GetWindowRect(h, &mut r) == 0 {
            return None;
        }
        tray_on_screen(r.left, r.top, r.right, r.bottom, st.size.0, st.size.1).then_some(r)
    }
}

fn place(st: &State, flags: u32) {
    let r = st.tb.rect;
    unsafe {
        SetWindowPos(
            st.tb.hwnd,
            null_mut(),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_NOZORDER | flags,
        );
    }
}

/// Слой наверх topmost-зоны, основной оверлей (если виден) ещё выше.
fn raise(st: &State) {
    let f = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    unsafe {
        SetWindowPos(st.tb.hwnd, HWND_TOPMOST, 0, 0, 0, 0, f);
        if st.visible {
            SetWindowPos(st.hwnd, HWND_TOPMOST, 0, 0, 0, 0, f);
        }
    }
}

/// Панель задач всплывает над слоем при клике по ней: поднять слой, только если порядок нарушен.
fn ensure_z(st: &State) {
    unsafe {
        let tray = FindWindowW(w("Shell_TrayWnd").as_ptr(), null());
        if tray.is_null() {
            return;
        }
        let mut h = GetWindow(st.tb.hwnd, GW_HWNDPREV);
        while !h.is_null() {
            if h == tray {
                raise(st);
                return;
            }
            h = GetWindow(h, GW_HWNDPREV);
        }
    }
}

fn apply(st: &mut State, a: u8) {
    st.tb.alpha = a;
    if st.tb.hwnd.is_null() {
        return;
    }
    unsafe {
        if a == 0 {
            if st.tb.visible {
                ShowWindow(st.tb.hwnd, SW_HIDE);
                st.tb.visible = false;
            }
            return;
        }
        SetLayeredWindowAttributes(st.tb.hwnd, 0, a, LWA_ALPHA);
    }
    if !st.tb.visible {
        place(st, SWP_SHOWWINDOW);
        st.tb.visible = true;
        raise(st);
    }
}

fn start_fade(st: &mut State, to: u8, dur: u32) {
    if dur == 0 || st.tb.alpha == to {
        st.tb.fade = None;
        unsafe { KillTimer(st.hwnd, T_TBFADE) };
        apply(st, to);
        return;
    }
    st.tb.fade = Some(Fade {
        from: st.tb.alpha,
        to,
        start: now_ms(),
        dur,
    });
    unsafe { SetTimer(st.hwnd, T_TBFADE, 16, None) };
}

pub fn fade_tick(st: &mut State) {
    let Some(f) = &st.tb.fade else {
        unsafe { KillTimer(st.hwnd, T_TBFADE) };
        return;
    };
    let el = now_ms().saturating_sub(f.start);
    let a = fade_alpha(f.from, f.to, el, f.dur);
    let done = el >= f.dur as u64;
    apply(st, a);
    if done {
        st.tb.fade = None;
        unsafe { KillTimer(st.hwnd, T_TBFADE) };
    }
}

fn set_accent(st: &State, tray: HWND, state: u32, color: u32) {
    let Some(f) = st.tb.swca else { return };
    let mut p = AccentPolicy {
        state,
        flags: 2,
        color,
        anim: 0,
    };
    let mut d = CompAttr {
        attr: WCA_ACCENT_POLICY,
        data: &mut p as *mut AccentPolicy as *mut c_void,
        size: size_of::<AccentPolicy>(),
    };
    unsafe { f(tray, &mut d) };
}

/// Вернуть стандартный вид панели: снять accent и попросить Explorer перерисовать тему.
fn restore_accent(st: &mut State) {
    if st.tb.look == TbLook::Normal {
        return;
    }
    st.tb.look = TbLook::Normal;
    unsafe {
        let tray = FindWindowW(w("Shell_TrayWnd").as_ptr(), null());
        if tray.is_null() {
            return;
        }
        set_accent(st, tray, ACCENT_DISABLED, 0);
        // не ждать Explorer: синхронный вызов отдаёт поток входящим сообщениям внутри `with`
        PostMessageW(tray, WM_THEMECHANGED, 0, 0);
    }
}

/// Кнопка «Свернуть все окна»: TrayShowDesktopButtonWClass внутри TrayNotifyWnd.
fn peek_button(tray: HWND) -> HWND {
    unsafe {
        let notify = FindWindowExW(tray, null_mut(), w("TrayNotifyWnd").as_ptr(), null());
        if notify.is_null() {
            return null_mut();
        }
        FindWindowExW(
            notify,
            null_mut(),
            w("TrayShowDesktopButtonWClass").as_ptr(),
            null(),
        )
    }
}

fn restore_peek() {
    unsafe {
        let tray = FindWindowW(w("Shell_TrayWnd").as_ptr(), null());
        if tray.is_null() {
            return;
        }
        let b = peek_button(tray);
        if b.is_null() {
            return;
        }
        let mut r: RECT = std::mem::zeroed();
        let hidden = IsWindowVisible(b) == 0;
        let collapsed = GetWindowRect(b, &mut r) == 0 || r.right <= r.left || r.bottom <= r.top;
        if !hidden && !collapsed {
            return;
        }
        if hidden {
            ShowWindowAsync(b, SW_SHOWNA);
            // дождаться, пока Explorer покажет полоску: пересчёт раскладки раньше показа её не вернёт
            for _ in 0..40 {
                if IsWindowVisible(b) != 0 {
                    break;
                }
                windows_sys::Win32::System::Threading::Sleep(5);
            }
        }
        // Пока полоска была скрыта, любой пересчёт раскладки панели схлопывает её до нулевой
        // высоты, и показ размер не возвращает – нажатие в угол перестаёт сворачивать окна.
        // «TraySettings» заставляет панель пересчитать раскладку. SMTO_BLOCK: не принимать
        // входящие сообщения во время ожидания (вызов идёт внутри `with`).
        let mut res = 0usize;
        SendMessageTimeoutW(
            tray,
            WM_SETTINGCHANGE,
            0,
            w("TraySettings").as_ptr() as LPARAM,
            SMTO_BLOCK | SMTO_ABORTIFHUNG,
            500,
            &mut res,
        );
    }
}

unsafe extern "system" fn app_cb(h: HWND, lp: LPARAM) -> i32 {
    let c = &mut *(lp as *mut (u32, (i32, i32), bool));
    if IsWindowVisible(h) == 0
        || IsIconic(h) != 0
        || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
    {
        return 1;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, &mut pid);
    let mut cloaked: i32 = 0;
    let mut r: RECT = zeroed();
    if pid == c.0
        || (DwmGetWindowAttribute(h, 14, &mut cloaked as *mut i32 as *mut _, 4) == 0
            && cloaked != 0)
        || GetWindowRect(h, &mut r) == 0
        || r.right <= r.left
        || r.bottom <= r.top
        || r.right <= 0
        || r.left >= c.1 .0
        || r.bottom <= 0
        || r.top >= c.1 .1
        || is_desktop_chrome(&window_class(h))
    {
        return 1;
    }
    c.2 = true;
    0
}

/// На основном мониторе нет ни одного окна обычного приложения.
fn desktop_empty(st: &State) -> bool {
    let mut ctx = (unsafe { GetCurrentProcessId() }, st.size, false);
    unsafe { EnumWindows(Some(app_cb), &mut ctx as *mut _ as LPARAM) };
    !ctx.2
}

fn look_tick(st: &mut State, now: u64) {
    if !st.display_on {
        return;
    }
    let tray = unsafe { FindWindowW(w("Shell_TrayWnd").as_ptr(), null()) };
    if tray.is_null() {
        return;
    }
    if look_active(st) {
        let (win, desk) = (st.cfg.taskbar_look_windows, st.cfg.taskbar_look_desktop);
        if win != desk && now.saturating_sub(st.tb.last_enum) >= LOOK_SCAN_MS {
            st.tb.last_enum = now;
            st.tb.desktop_empty = desktop_empty(st);
        }
        let fg = unsafe { GetForegroundWindow() };
        let shell_open = !fg.is_null() && is_shell_open(&window_class(fg));
        let look = taskbar_look(win, desk, st.tb.desktop_empty, shell_open);
        // Explorer сбрасывает вид сам: переустанавливаем на каждом тике
        match look {
            TbLook::Normal => restore_accent(st),
            TbLook::Black => set_accent(st, tray, ACCENT_GRADIENT, 0xFF00_0000),
            TbLook::Clear => set_accent(st, tray, ACCENT_TRANSPARENT, 0),
            TbLook::Blur => set_accent(st, tray, ACCENT_ACRYLIC, 0x0100_0000),
        }
        if look != TbLook::Normal {
            st.tb.look = look;
        }
    }
    if st.cfg.taskbar_hide_peek {
        let b = peek_button(tray);
        if !b.is_null() && unsafe { IsWindowVisible(b) } != 0 {
            unsafe { ShowWindowAsync(b, SW_HIDE) };
        }
        st.tb.peek_hidden = true;
    }
}

pub fn tick(st: &mut State) {
    if st.closing {
        return;
    }
    let now = now_ms();
    look_tick(st, now);
    if layer_wanted(st) {
        layer_tick(st);
    }
    icons::tick(st, now);
}

fn layer_tick(st: &mut State) {
    if st.tb.hwnd.is_null() {
        return;
    }
    let now = now_ms();
    let rect = tray_rect(st);
    let fg = unsafe { GetForegroundWindow() };
    let foreign = !fg.is_null() && fg != st.hwnd;
    let shell = foreign && is_shell_class(&window_class(fg));
    let full = foreign && !shell && is_fullscreen(st, fg);
    let hidden = rect.is_none() || shell || full;
    let hover = rect.is_some_and(|r| unsafe {
        let mut p: POINT = zeroed();
        GetCursorPos(&mut p) != 0
            && p.x >= r.left
            && p.x < r.right
            && p.y >= r.top
            && p.y < r.bottom
    });
    if hover {
        st.tb.last_hover = now;
    }
    if let Some(r) = rect {
        let c = st.tb.rect;
        if (r.left, r.top, r.right, r.bottom) != (c.left, c.top, c.right, c.bottom) {
            st.tb.rect = r;
            if st.tb.visible {
                place(st, 0);
            }
        }
    }
    let on = taskbar_layer_on(hidden, hover, now, st.tb.last_hover);
    let target = if on {
        (st.cfg.taskbar_level_pct.min(100) * 255 / 100) as u8
    } else {
        0
    };
    if target != st.tb.goal {
        st.tb.goal = target;
        let dur = if rect.is_none() || full {
            0
        } else if on {
            FADE_IN_MS
        } else {
            FADE_OUT_MS
        };
        start_fade(st, target, dur);
    } else if st.tb.visible {
        ensure_z(st);
    }
}
