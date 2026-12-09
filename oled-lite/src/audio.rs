//! «Идёт звонок или играет звук»: пик громкости динамиков и микрофона (IAudioMeterInformation).
//! COM через vtable вручную; ole32 грузится только при включённой функции (sound_keeps_on).
//! Вызывать вне займа State: вызовы уходят в службу звука.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const CLSID_ENUM: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);
const IID_ENUM: GUID = GUID::from_u128(0xA95664D2_9614_4F35_A746_DE8DB63617E6);
const IID_METER: GUID = GUID::from_u128(0xC02216F6_8C67_4B5B_9D00_D008E73E0064);
const CLSCTX_ALL: u32 = 23;
const COINIT_APARTMENTTHREADED: u32 = 2;
/// Тише этого пика - тишина: динамики - любой звук, микрофон - уровень речи
/// (программа, постоянно держащая микрофон, иначе запретила бы гашение навсегда).
const PEAK_MIN: [f32; 2] = [0.0005, 0.05];
/// Конечные точки переполучаются раз в столько мс (смена наушников, микрофона).
const REACQUIRE_MS: u64 = 30_000;
const E_RENDER: i32 = 0;
const E_CAPTURE: i32 = 1;
const E_CONSOLE: i32 = 0;
const E_COMMUNICATIONS: i32 = 2;
/// HRESULT_FROM_WIN32(ERROR_NOT_FOUND): у IMMDeviceEnumerator нет устройства по умолчанию.
const E_NOTFOUND: i32 = 0x8007_0490_u32 as i32;

type CoInitFn = unsafe extern "system" fn(*const c_void, u32) -> i32;
type CoCreateFn =
    unsafe extern "system" fn(*const GUID, *mut c_void, u32, *const GUID, *mut *mut c_void) -> i32;
type CoUninitFn = unsafe extern "system" fn();

struct Audio {
    ole: HMODULE,
    /// CoInitializeEx удался: при выходе нужен CoUninitialize.
    co_ok: bool,
    create: CoCreateFn,
    uninit: CoUninitFn,
    enumerator: *mut c_void,
    /// Динамики и микрофон; null - нет устройства.
    meters: [*mut c_void; 2],
    /// Когда получены конечные точки; 0 - получить заново.
    at: u64,
    /// Ошибок вызова подряд: со второй перечислитель создаётся заново.
    errors: u32,
}

thread_local! {
    static AUDIO: RefCell<Option<Audio>> = const { RefCell::new(None) };
    /// Когда не удался запуск (ole32, COM): повтор не чаще раза в REACQUIRE_MS.
    static START_FAILED: Cell<u64> = const { Cell::new(0) };
}

unsafe fn vt(p: *mut c_void, i: usize) -> *const c_void {
    *(*(p as *const *const *const c_void)).add(i)
}

unsafe fn release(p: *mut c_void) {
    if !p.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(vt(p, 2));
        f(p);
    }
}

/// Звук на динамиках или микрофоне сейчас. Первый вызов грузит ole32 и инициализирует COM.
pub fn poll(now: u64) -> bool {
    AUDIO.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else {
            return false;
        };
        if a.is_none() {
            let failed = START_FAILED.get();
            if failed != 0 && now.saturating_sub(failed) < REACQUIRE_MS {
                return false;
            }
            *a = unsafe { start() };
            START_FAILED.set(if a.is_none() { now.max(1) } else { 0 });
        }
        a.as_mut().is_some_and(|au| unsafe { au.heard(now) })
    })
}

/// Освободить объекты и COM, выгрузить ole32 (функцию выключили, выход). Не запускалось - ничего.
pub fn release_all() {
    AUDIO.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut() {
            a.take();
        }
    });
}

unsafe fn start() -> Option<Audio> {
    let name: Vec<u16> = "ole32.dll\0".encode_utf16().collect();
    let ole = LoadLibraryW(name.as_ptr());
    if ole.is_null() {
        return None;
    }
    let f = |n: &std::ffi::CStr| GetProcAddress(ole, n.as_ptr() as *const u8);
    let (Some(init), Some(create), Some(uninit)) = (
        f(c"CoInitializeEx"),
        f(c"CoCreateInstance"),
        f(c"CoUninitialize"),
    ) else {
        FreeLibrary(ole);
        return None;
    };
    type Proc = unsafe extern "system" fn() -> isize;
    let init = std::mem::transmute::<Proc, CoInitFn>(init);
    let co_ok = init(null(), COINIT_APARTMENTTHREADED) >= 0;
    Some(Audio {
        ole,
        co_ok,
        create: std::mem::transmute::<Proc, CoCreateFn>(create),
        uninit: std::mem::transmute::<Proc, CoUninitFn>(uninit),
        enumerator: null_mut(),
        meters: [null_mut(); 2],
        at: 0,
        errors: 0,
    })
}

impl Audio {
    unsafe fn heard(&mut self, now: u64) -> bool {
        if self.at == 0 || now.saturating_sub(self.at) >= REACQUIRE_MS {
            self.acquire(now);
        }
        let (mut any, mut ok) = (false, false);
        for (&m, min) in self.meters.iter().zip(PEAK_MIN) {
            if m.is_null() {
                continue;
            }
            // IAudioMeterInformation::GetPeakValue
            let f: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32 =
                std::mem::transmute(vt(m, 3));
            let mut p = 0f32;
            if f(m, &mut p) < 0 {
                self.at = 0;
                self.errors += 1;
            } else {
                ok = true;
                any |= p > min;
            }
        }
        if ok {
            self.errors = 0;
        }
        any
    }

    unsafe fn acquire(&mut self, now: u64) {
        self.release_meters();
        self.at = now.max(1);
        if self.errors >= 2 {
            release(self.enumerator);
            self.enumerator = null_mut();
            self.errors = 0;
        }
        if self.enumerator.is_null() {
            let mut en = null_mut();
            if (self.create)(&CLSID_ENUM, null_mut(), CLSCTX_ALL, &IID_ENUM, &mut en) < 0 {
                return;
            }
            self.enumerator = en;
        }
        self.meters[0] = self.meter(E_RENDER, E_CONSOLE);
        let mic = self.meter(E_CAPTURE, E_COMMUNICATIONS);
        self.meters[1] = if mic.is_null() {
            self.meter(E_CAPTURE, E_CONSOLE)
        } else {
            mic
        };
    }

    /// Пикометр устройства по умолчанию; null - устройства нет или ошибка.
    unsafe fn meter(&mut self, flow: i32, role: i32) -> *mut c_void {
        // IMMDeviceEnumerator::GetDefaultAudioEndpoint
        let get: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 =
            std::mem::transmute(vt(self.enumerator, 4));
        let mut dev = null_mut();
        let hr = get(self.enumerator, flow, role, &mut dev);
        if hr < 0 {
            // «устройства нет» (нет микрофона) - не поломка перечислителя
            if hr != E_NOTFOUND {
                self.errors += 1;
            }
            return null_mut();
        }
        // IMMDevice::Activate
        let act: unsafe extern "system" fn(
            *mut c_void,
            *const GUID,
            u32,
            *const c_void,
            *mut *mut c_void,
        ) -> i32 = std::mem::transmute(vt(dev, 3));
        let mut m = null_mut();
        if act(dev, &IID_METER, CLSCTX_ALL, null(), &mut m) < 0 {
            m = null_mut();
            self.errors += 1;
        }
        release(dev);
        m
    }

    unsafe fn release_meters(&mut self) {
        for m in &mut self.meters {
            release(*m);
            *m = null_mut();
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        unsafe {
            self.release_meters();
            release(self.enumerator);
            self.enumerator = null_mut();
            if self.co_ok {
                (self.uninit)();
            }
            FreeLibrary(self.ole);
        }
    }
}
