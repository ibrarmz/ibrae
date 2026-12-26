//! Linux, native Wayland: the island as a layer-shell surface (wlr-layer-shell,
//! supported by KDE Plasma, Hyprland, Sway, niri, COSMIC… but not GNOME).
//!
//! A layer surface is anchored to a monitor edge by the compositor itself: it
//! sits at the very top, over panels, never in the task switcher, and renders
//! at the monitor's own scale (no blurry XWayland upscaling). Where it isn't
//! available the island keeps running through XWayland (main.rs).
//!
//! libgtk-layer-shell is opened at run time, so the packages don't depend on
//! it: without it, nothing changes.

use libloading::{Library, Symbol};
use std::{
    ffi::{c_char, c_int, c_void},
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};
use tauri::WebviewWindow;

/// Set in main.rs before GTK starts: this run uses a layer surface.
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

// gtk-layer-shell enums.
const LAYER_OVERLAY: c_int = 3;
const EDGE_LEFT: c_int = 0;
const EDGE_TOP: c_int = 2;
const KEYBOARD_ON_DEMAND: c_int = 2;

fn lib() -> Option<&'static Library> {
    static LIB: OnceLock<Option<Library>> = OnceLock::new();
    LIB.get_or_init(|| unsafe { Library::new("libgtk-layer-shell.so.0").ok() }).as_ref()
}

/// Decided before GTK starts (it picks Wayland or X11 once). Wayland session,
/// not GNOME (no layer-shell there), library installed, and not turned off
/// with ISLAND_BACKEND=x11. The compositor itself is asked later, in `init`.
pub fn choose() -> bool {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let forced = std::env::var("ISLAND_BACKEND").ok();
    let gnome = std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|d| d.split(':').any(|s| s.eq_ignore_ascii_case("GNOME")));
    let on = match forced.as_deref() {
        Some("x11") => false,
        Some("wayland") => wayland,
        _ => wayland && !gnome,
    } && lib().is_some();
    ACTIVE.store(on, Ordering::Relaxed);
    on
}

/// Marks a GDK_BACKEND=x11 set by the island itself (not by the user).
pub const OWN_BACKEND: &str = "ISLAND_OWN_GDK_BACKEND";

/// GDK_BACKEND=x11 came from a previous island, not from the user: set by us
/// (marker), or inherited by the copy restarting after an update (older
/// versions set it without a marker). To force XWayland use ISLAND_BACKEND=x11.
pub fn inherited_x11(gdk_backend: Option<&str>, marked: bool, restarted: bool) -> bool {
    gdk_backend == Some("x11") && (marked || restarted)
}

type WinFn = unsafe extern "C" fn(*mut c_void);
type WinIntFn = unsafe extern "C" fn(*mut c_void, c_int);
type WinInt2Fn = unsafe extern "C" fn(*mut c_void, c_int, c_int);
type WinStrFn = unsafe extern "C" fn(*mut c_void, *const c_char);
type WinPtrFn = unsafe extern "C" fn(*mut c_void, *mut c_void);
type BoolFn = unsafe extern "C" fn() -> c_int;

fn gtk_window(win: &WebviewWindow) -> Option<gtk::ApplicationWindow> {
    win.gtk_window().ok()
}

fn raw(gw: &gtk::ApplicationWindow) -> *mut c_void {
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::*;
    let w: *mut gtk::ffi::GtkWindow = gw.upcast_ref::<gtk::Window>().to_glib_none().0;
    w as *mut c_void
}

/// Turn the (not yet shown) island window into a layer surface. Must run on
/// the main thread before the window is mapped. false: the compositor has no
/// layer-shell, and the caller restarts the island on XWayland.
pub fn init(win: &WebviewWindow) -> bool {
    let (Some(lib), Some(gw)) = (lib(), gtk_window(win)) else { return false };
    unsafe {
        let supported: Result<Symbol<BoolFn>, _> = lib.get(b"gtk_layer_is_supported\0");
        if supported.is_ok_and(|f| f() == 0) {
            return false;
        }
        let (Ok(init), Ok(layer), Ok(anchor), Ok(zone)) = (
            lib.get::<WinFn>(b"gtk_layer_init_for_window\0"),
            lib.get::<WinIntFn>(b"gtk_layer_set_layer\0"),
            lib.get::<WinInt2Fn>(b"gtk_layer_set_anchor\0"),
            lib.get::<WinIntFn>(b"gtk_layer_set_exclusive_zone\0"),
        ) else {
            return false;
        };
        let w = raw(&gw);
        {
            use gtk::prelude::*;
            // A layer surface takes the window's size *request*, not its default
            // size: without one the webview gets no first frame and nothing shows.
            gw.set_size_request(crate::hit::WIN_W as i32, crate::hit::WIN_H as i32);
            // tao gives undecorated Wayland windows a CSD titlebar; a layer surface has none.
            gw.set_titlebar(None::<&gtk::Widget>);
        }
        init(w);
        if let Ok(ns) = lib.get::<WinStrFn>(b"gtk_layer_set_namespace\0") {
            ns(w, c"ibrae".as_ptr());
        }
        // Above normal windows and panels, like the topmost window on Windows;
        // the UI slides the island away over maximized / fullscreen windows.
        layer(w, LAYER_OVERLAY);
        anchor(w, EDGE_TOP, 1);
        anchor(w, EDGE_LEFT, 1);
        // -1: ignore other surfaces' reserved space, so it sits over a top panel.
        zone(w, -1);
        // Takes the keyboard only when clicked (notes, Ajustes fields).
        if let Ok(kb) = lib.get::<WinIntFn>(b"gtk_layer_set_keyboard_mode\0") {
            kb(w, KEYBOARD_ON_DEMAND);
        }
    }
    true
}

/// Put the surface on the monitor whose logical top-left corner is `origin`,
/// `left` logical px from its left edge.
pub fn place(win: &WebviewWindow, origin: (i32, i32), left: i32) {
    let w2 = win.clone();
    let _ = win.run_on_main_thread(move || {
        let (Some(lib), Some(gw)) = (lib(), gtk_window(&w2)) else { return };
        unsafe {
            let w = raw(&gw);
            if let (Some(mon), Ok(set_monitor)) = (gdk_monitor_at(&gw, origin), lib.get::<WinPtrFn>(b"gtk_layer_set_monitor\0")) {
                use gtk::glib::translate::ToGlibPtr;
                let m: *mut gtk::gdk::ffi::GdkMonitor = mon.to_glib_none().0;
                set_monitor(w, m as *mut c_void);
            }
            if let Ok(margin) = lib.get::<WinInt2Fn>(b"gtk_layer_set_margin\0") {
                margin(w, EDGE_LEFT, left.max(0));
                margin(w, EDGE_TOP, 0);
            }
        }
    });
}

/// The GDK monitor with that logical origin (Tauri's monitor list has no handle).
fn gdk_monitor_at(gw: &gtk::ApplicationWindow, (x, y): (i32, i32)) -> Option<gtk::gdk::Monitor> {
    use gtk::prelude::*;
    let display = gw.display();
    (0..display.n_monitors()).filter_map(|i| display.monitor(i)).find(|m| {
        let g = m.geometry();
        (g.x() - x).abs() <= 1 && (g.y() - y).abs() <= 1
    })
}

#[cfg(test)]
mod tests {
    use super::inherited_x11;

    #[test]
    fn only_our_own_x11_is_dropped() {
        // Restart after updating from a version that always set it.
        assert!(inherited_x11(Some("x11"), false, true));
        // Set by this version (marker).
        assert!(inherited_x11(Some("x11"), true, false));
        // The user's own choice stays.
        assert!(!inherited_x11(Some("x11"), false, false));
        assert!(!inherited_x11(Some("wayland"), true, true));
        assert!(!inherited_x11(None, true, true));
    }
}
