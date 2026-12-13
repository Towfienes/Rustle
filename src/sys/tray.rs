// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Notification-area icon for the watcher: a hidden window, a right-click menu
//! and balloon notifications. Plain Win32, so the watcher costs a few MB.
use super::ffi::*;
use crate::art::Look;
use std::cell::RefCell;
use std::collections::VecDeque;

const CALLBACK_MSG: u32 = WM_USER + 1;
const ICON_ID: u32 = 1;

const CMD_OPEN: usize = 1;
const CMD_RESTORE: usize = 2;
const CMD_GAME: usize = 4;
const CMD_OPTIMIZE: usize = 5;
const CMD_UPDATE: usize = 6;
/// Resting apps take the ids from here up, in menu order.
const CMD_WAKE: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    Restore,
    ToggleGame,
    BalloonClicked,
    /// A resting app picked in the menu, by its unit label.
    Wake(String),
    OptimizeRam,
    Update,
}

/// What the right-click menu lists besides its fixed items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuModel {
    /// Resting apps: (unit label, menu text).
    pub resting: Vec<(String, String)>,
    /// A newer version ready to install.
    pub update: Option<String>,
}

thread_local! {
    static EVENTS: RefCell<VecDeque<TrayEvent>> = const { RefCell::new(VecDeque::new()) };
    static TASKBAR_CREATED: RefCell<u32> = const { RefCell::new(0) };
    static READD: RefCell<bool> = const { RefCell::new(false) };
    static GAME_ON: RefCell<bool> = const { RefCell::new(false) };
    static MENU: RefCell<MenuModel> = RefCell::new(MenuModel::default());
}

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
    tip: String,
    look: Look,
    dot: bool,
}

fn push(e: TrayEvent) {
    EVENTS.with(|q| q.borrow_mut().push_back(e));
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == CALLBACK_MSG {
            match l as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => push(TrayEvent::Open),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                NIN_BALLOONUSERCLICK => push(TrayEvent::BalloonClicked),
                _ => {}
            }
            return 0;
        }
        if msg == TASKBAR_CREATED.with(|t| *t.borrow()) && msg != 0 {
            // Explorer restarted: the icon is gone and must be added again.
            READD.with(|r| *r.borrow_mut() = true);
            return 0;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

unsafe fn show_menu(hwnd: HWND) {
    let model = MENU.with(|m| m.borrow().clone());
    unsafe {
        let menu = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            AppendMenuW(menu, flags, id, wide(text).as_ptr());
        };
        add(MF_STRING, CMD_OPEN, "Open Rustle");
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        if !model.resting.is_empty() {
            add(MF_STRING | MF_GRAYED, 0, "Resting · click one to wake it");
            for (i, (_, text)) in model.resting.iter().enumerate() {
                add(MF_STRING, CMD_WAKE + i, &format!("    {text}"));
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        }
        add(MF_STRING, CMD_OPTIMIZE, "Optimize RAM now");
        let game = GAME_ON.with(|g| *g.borrow());
        let flags = if game {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        add(flags, CMD_GAME, "Game mode");
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        if let Some(v) = &model.update {
            add(MF_STRING, CMD_UPDATE, &format!("Update to {v}"));
        }
        add(MF_STRING, CMD_RESTORE, "Quit Rustle (put everything back)");
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        // Required so the menu closes when the user clicks elsewhere.
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        match cmd as usize {
            CMD_OPEN => push(TrayEvent::Open),
            CMD_RESTORE => push(TrayEvent::Restore),
            CMD_GAME => push(TrayEvent::ToggleGame),
            CMD_OPTIMIZE => push(TrayEvent::OptimizeRam),
            CMD_UPDATE => push(TrayEvent::Update),
            c if c >= CMD_WAKE => {
                if let Some((label, _)) = model.resting.get(c - CMD_WAKE) {
                    push(TrayEvent::Wake(label.clone()));
                }
            }
            _ => {}
        }
    }
}

/// Build an HICON from straight-alpha RGBA.
pub fn icon_from_rgba(rgba: &[u8], size: u32) -> HICON {
    let mut bgra = rgba.to_vec();
    for p in bgra.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    // 1-bpp AND mask, rows padded to 16 bits; all zero because alpha does the masking.
    let mask_row = (size as usize).div_ceil(16) * 2;
    let mask = vec![0u8; mask_row * size as usize];
    unsafe {
        CreateIcon(
            GetModuleHandleW(std::ptr::null()),
            size as i32,
            size as i32,
            1,
            32,
            mask.as_ptr(),
            bgra.as_ptr(),
        )
    }
}

fn mark(look: Look, dot: bool) -> HICON {
    let want = unsafe {
        GetSystemMetrics(49 /* SM_CXSMICON */)
    }
    .max(16) as u32;
    let (px, size) = crate::art::tray_mark(look, want);
    if dot {
        icon_from_rgba(&crate::art::with_update_dot(px, size), size)
    } else {
        icon_from_rgba(px, size)
    }
}

impl Tray {
    pub fn new(tip: &str) -> Option<Tray> {
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let class = wide("RustleTrayWindow");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: 0,
                hCursor: 0,
                hbrBackground: 0,
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
                hIconSm: 0,
            };
            RegisterClassExW(&wc);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                wide("Rustle tray").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                inst,
                std::ptr::null(),
            );
            if hwnd == 0 {
                return None;
            }
            TASKBAR_CREATED.with(|t| {
                *t.borrow_mut() = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())
            });
            let icon = mark(Look::Awake, false);
            let tray = Tray {
                hwnd,
                icon,
                tip: tip.to_owned(),
                look: Look::Awake,
                dot: false,
            };
            tray.add();
            Some(tray)
        }
    }

    fn base(&self) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = self.hwnd;
        d.uID = ICON_ID;
        d
    }

    fn add(&self) {
        let mut d = self.base();
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = CALLBACK_MSG;
        d.hIcon = self.icon;
        fill_wide(&mut d.szTip, &self.tip);
        unsafe { Shell_NotifyIconW(NIM_ADD, &d) };
    }

    /// Copper coin, green with patina while apps rest, amber in game mode; a light dot when
    /// a new version is ready.
    pub fn set_look(&mut self, look: Look, dot: bool) {
        GAME_ON.with(|g| *g.borrow_mut() = look == Look::Game);
        if look == self.look && dot == self.dot {
            return;
        }
        self.look = look;
        self.dot = dot;
        let old = self.icon;
        self.icon = mark(look, dot);
        let mut d = self.base();
        d.uFlags = NIF_ICON;
        d.hIcon = self.icon;
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
            DestroyIcon(old);
        }
    }

    /// The resting apps and update the next right-click shows.
    pub fn set_menu(&self, model: MenuModel) {
        MENU.with(|m| *m.borrow_mut() = model);
    }

    pub fn set_tip(&mut self, tip: &str) {
        if tip == self.tip {
            return;
        }
        self.tip = tip.to_owned();
        let mut d = self.base();
        d.uFlags = NIF_TIP | NIF_SHOWTIP;
        fill_wide(&mut d.szTip, tip);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    pub fn balloon(&self, title: &str, text: &str) {
        let mut d = self.base();
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        fill_wide(&mut d.szInfoTitle, title);
        fill_wide(&mut d.szInfo, text);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    /// Dispatch pending window messages and return what the user did.
    pub fn pump(&self) -> Vec<TrayEvent> {
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if READD.with(|r| std::mem::take(&mut *r.borrow_mut())) {
            self.add();
        }
        EVENTS.with(|q| q.borrow_mut().drain(..).collect())
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let d = self.base();
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &d);
            DestroyIcon(self.icon);
            DestroyWindow(self.hwnd);
        }
    }
}
