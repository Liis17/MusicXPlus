// Playback buttons under the window preview on the taskbar.
use crate::{Language, player::Action, tray};
use async_channel::Sender;
use std::cell::{Cell, RefCell};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        },
        UI::{
            Shell::{
                DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, THB_FLAGS,
                THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_ENABLED, THBN_CLICKED, THUMBBUTTON,
                TaskbarList,
            },
            WindowsAndMessaging::{
                GetSystemMetrics, HICON, PostMessageW, RegisterWindowMessageW, SM_CXSMICON, WM_APP,
                WM_COMMAND, WM_NCDESTROY, WM_SETTINGCHANGE,
            },
        },
    },
    core::{Owned, Result, w},
};

const REDRAW: u32 = WM_APP + 2;
const PREVIOUS: u32 = 1;
const TOGGLE: u32 = 2;
const NEXT: u32 = 3;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct State {
    pub playing: bool,
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
    pub language: Language,
}

type Icons = [Owned<HICON>; 4];

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    static STATE: Cell<State> = Cell::default();
    static CLICKS: RefCell<Option<Sender<Action>>> = const { RefCell::new(None) };
    // Exists only after Windows has created the taskbar button.
    static TASKBAR: RefCell<Option<ITaskbarList3>> = const { RefCell::new(None) };
    // The taskbar keeps using the handles, so they live until the next set.
    static ICONS: RefCell<Option<Icons>> = const { RefCell::new(None) };
}

pub fn install(window: &gpui::Window, clicks: Sender<Action>) {
    let Some(hwnd) = tray::hwnd(window) else {
        return;
    };
    CLICKS.set(Some(clicks));
    WINDOW.set(Some(hwnd));
    unsafe {
        let created = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
        let _ = SetWindowSubclass(hwnd, Some(messages), 2, created as usize);
    }
}

// Called on every change of the player, but Windows hears only about the visible ones.
pub fn update(state: State) {
    if STATE.replace(state) != state
        && let Some(hwnd) = WINDOW.get()
        && let Some(taskbar) = taskbar()
    {
        let _ = unsafe { taskbar.ThumbBarUpdateButtons(hwnd, &buttons()) };
    }
}

// COM calls can deliver other messages, so nothing stays borrowed during them.
fn taskbar() -> Option<ITaskbarList3> {
    TASKBAR.with_borrow(Clone::clone)
}

// Hiding the window or restarting Explorer removes the taskbar button with its
// toolbar. The new button gets the toolbar again.
fn add(hwnd: HWND) -> Result<()> {
    unsafe {
        let taskbar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
        taskbar.HrInit()?;
        let old = ICONS.replace(icons());
        taskbar.ThumbBarAddButtons(hwnd, &buttons())?;
        drop(old);
        TASKBAR.set(Some(taskbar));
    }
    Ok(())
}

fn redraw(hwnd: HWND) {
    if let Some(taskbar) = taskbar() {
        let old = ICONS.replace(icons());
        let _ = unsafe { taskbar.ThumbBarUpdateButtons(hwnd, &buttons()) };
        drop(old);
    }
}

fn buttons() -> [THUMBBUTTON; 3] {
    let state = STATE.get();
    let text = state.language.strings();
    let (glyph, label) = if state.playing {
        (2, text.pause)
    } else {
        (1, text.play)
    };
    [
        (PREVIOUS, 0, text.previous_track, state.previous),
        (TOGGLE, glyph, label, state.toggle),
        (NEXT, 3, text.next_track, state.next),
    ]
    .map(|(id, glyph, label, enabled)| {
        let mut button = THUMBBUTTON {
            dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
            iId: id,
            hIcon: ICONS.with_borrow(|icons| icons.as_ref().map_or_default(|i| *i[glyph])),
            dwFlags: if enabled { THBF_ENABLED } else { THBF_DISABLED },
            ..Default::default()
        };
        for (dst, unit) in button.szTip.iter_mut().zip(label.encode_utf16()) {
            *dst = unit;
        }
        button
    })
}

// The preview follows the color of the taskbar, not the color of application windows.
fn light_taskbar() -> bool {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    }
    .is_ok()
        && value != 0
}

fn icons() -> Option<Icons> {
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let shade = if light_taskbar() { 0x20 } else { 0xff };
    let icon = |shape| tray::create_icon(side, shade, &coverage(shape, side as usize));
    Some([
        icon(previous)?,
        icon(play)?,
        icon(pause)?,
        icon(|x, y| previous(1. - x, y))?,
    ])
}

// The shapes fill a square from 0 to 1.
fn play(x: f32, y: f32) -> bool {
    (0.2..0.9).contains(&x) && (y - 0.5).abs() < 0.4 * (0.9 - x) / 0.7
}

fn pause(x: f32, y: f32) -> bool {
    (0.1..0.9).contains(&y) && ((0.2..0.4).contains(&x) || (0.6..0.8).contains(&x))
}

fn previous(x: f32, y: f32) -> bool {
    let bar = (0.1..0.22).contains(&x) && (0.12..0.88).contains(&y);
    bar || (0.28..0.88).contains(&x) && (y - 0.5).abs() < 0.38 * (x - 0.28) / 0.6
}

// Opacity of each pixel, from 8 x 8 samples inside it.
fn coverage(shape: fn(f32, f32) -> bool, side: usize) -> Vec<u8> {
    const SAMPLES: usize = 8;
    let at = |pixel: usize, sample: usize| {
        (pixel as f32 + (sample as f32 + 0.5) / SAMPLES as f32) / side as f32
    };
    (0..side * side)
        .map(|i| {
            let inside = (0..SAMPLES * SAMPLES)
                .filter(|s| shape(at(i % side, s % SAMPLES), at(i / side, s / SAMPLES)))
                .count();
            (inside * 255 / (SAMPLES * SAMPLES)) as u8
        })
        .collect()
}

unsafe extern "system" fn messages(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    created: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND if (wp.0 >> 16) as u32 & 0xffff == THBN_CLICKED => {
                let action = match wp.0 as u32 & 0xffff {
                    PREVIOUS => Action::Previous,
                    TOGGLE => Action::Toggle,
                    NEXT => Action::Next,
                    _ => return LRESULT(0),
                };
                CLICKS.with_borrow(|clicks| {
                    if let Some(clicks) = clicks {
                        let _ = clicks.try_send(action);
                    }
                });
                return LRESULT(0);
            }
            // Windows waits for the answer to this one and rejects COM calls meanwhile.
            WM_SETTINGCHANGE => {
                let _ = PostMessageW(Some(hwnd), REDRAW, WPARAM(0), LPARAM(0));
            }
            REDRAW => {
                redraw(hwnd);
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                WINDOW.set(None);
                let _ = RemoveWindowSubclass(hwnd, Some(messages), id);
            }
            _ if msg != 0 && msg as usize == created => {
                let _ = add(hwnd);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_can_be_created_and_next_mirrors_previous() {
        assert!(icons().is_some());
        let left = coverage(previous, 16);
        let right = coverage(|x, y| previous(1. - x, y), 16);
        for (a, b) in left.chunks(16).zip(right.chunks(16)) {
            assert!(a.iter().rev().zip(b).all(|(a, b)| a.abs_diff(*b) < 16));
        }
        assert!(left.contains(&255) && left.contains(&0));
    }

    #[test]
    fn buttons_follow_the_player() {
        STATE.set(State {
            playing: true,
            previous: true,
            toggle: true,
            next: false,
            language: Language::English,
        });
        let tips = |buttons: [THUMBBUTTON; 3]| {
            buttons.map(|b| {
                let end = b.szTip.iter().position(|c| *c == 0).unwrap();
                String::from_utf16(&b.szTip[..end]).unwrap()
            })
        };
        let shown = buttons();
        assert_eq!(shown.map(|b| b.iId), [PREVIOUS, TOGGLE, NEXT]);
        assert_eq!(
            shown.map(|b| b.dwFlags),
            [THBF_ENABLED, THBF_ENABLED, THBF_DISABLED]
        );
        assert_eq!(tips(shown), ["Previous", "Pause", "Next"]);
        STATE.set(State::default());
        assert_eq!(buttons()[1].dwFlags, THBF_DISABLED);
    }
}
