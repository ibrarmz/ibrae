//! Hyprland and Sway: neither has the KWin script's hooks, and on a layer
//! surface (or under XWayland) X11 can't see their native windows. Their own
//! IPC sockets answer what we need: whether the focused window is fullscreen
//! (Hyprland: or maximized) over the island, and where the cursor is, for the
//! "cursor" monitor mode. Sway's IPC has no cursor position; its focused output
//! follows the cursor between monitors, so we use that output's centre.
//!
//! Asked from the Linux covered loop (`hit::watch_covered`), a few times a
//! second at most and the cursor only in "cursor" mode. All points are in the
//! compositor's logical coordinates. The JSON readers are pure and tested.

use crate::hit::Cover;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

pub enum Wm {
    Hyprland(PathBuf),
    Sway(PathBuf),
}

/// The compositor we know how to ask, if it's one of them.
pub fn detect() -> Option<Wm> {
    if let Some(sig) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        // Hyprland ≥ 0.40 lives in XDG_RUNTIME_DIR, older ones in /tmp.
        let candidates = runtime.into_iter().map(|r| r.join("hypr")).chain([PathBuf::from("/tmp/hypr")]);
        for dir in candidates {
            let sock = dir.join(&sig).join(".socket.sock");
            if sock.exists() {
                return Some(Wm::Hyprland(sock));
            }
        }
    }
    let sway = std::env::var_os("SWAYSOCK").map(PathBuf::from).filter(|p| p.exists())?;
    Some(Wm::Sway(sway))
}

impl Wm {
    pub fn name(&self) -> &'static str {
        match self {
            Wm::Hyprland(_) => "Hyprland",
            Wm::Sway(_) => "Sway",
        }
    }

    /// Whether the focused window covers `island`, fullscreen or maximized
    /// (Sway has no maximize). None when the compositor didn't answer.
    pub fn covers(&self, island: (f64, f64)) -> Option<Cover> {
        match self {
            Wm::Hyprland(sock) => hypr_covers(&hypr(sock, "j/activewindow")?, island),
            Wm::Sway(sock) => Some(sway_covers(&sway(sock, GET_TREE)?, island)),
        }
    }

    /// A point on the monitor the cursor is on.
    pub fn cursor(&self) -> Option<(f64, f64)> {
        match self {
            Wm::Hyprland(sock) => hypr_cursor(&hypr(sock, "j/cursorpos")?),
            Wm::Sway(sock) => sway_cursor(&sway(sock, GET_OUTPUTS)?),
        }
    }
}

fn connect(sock: &PathBuf) -> Option<UnixStream> {
    let s = UnixStream::connect(sock).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
    Some(s)
}

/// Hyprland: one request per connection, the answer ends at EOF.
fn hypr(sock: &PathBuf, req: &str) -> Option<Value> {
    let mut s = connect(sock)?;
    s.write_all(req.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    serde_json::from_str(&out).ok()
}

const GET_OUTPUTS: u32 = 3;
const GET_TREE: u32 = 4;

/// Sway (i3 IPC): "i3-ipc", payload length and type (native endian), payload.
fn sway(sock: &PathBuf, kind: u32) -> Option<Value> {
    let mut s = connect(sock)?;
    let mut msg = b"i3-ipc".to_vec();
    msg.extend_from_slice(&0u32.to_ne_bytes());
    msg.extend_from_slice(&kind.to_ne_bytes());
    s.write_all(&msg).ok()?;
    let mut head = [0u8; 14];
    s.read_exact(&mut head).ok()?;
    let len = u32::from_ne_bytes(head[6..10].try_into().ok()?) as usize;
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn inside((px, py): (f64, f64), x: f64, y: f64, w: f64, h: f64) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// `j/activewindow`: `fullscreen` is 0 none, 1 maximized, 2 fullscreen (3 both)
/// on Hyprland ≥ 0.42; before, a bool plus `fullscreenMode` (0 fullscreen,
/// 1 maximized). No window focused: `{}`.
fn hypr_covers(win: &Value, island: (f64, f64)) -> Option<Cover> {
    let obj = win.as_object()?;
    if obj.is_empty() {
        return Some(Cover::None);
    }
    let kind = match &win["fullscreen"] {
        Value::Bool(false) => Cover::None,
        Value::Bool(true) if win["fullscreenMode"].as_i64() == Some(1) => Cover::Max,
        Value::Bool(true) => Cover::Full,
        v => match v.as_i64().unwrap_or(0) {
            0 => Cover::None,
            1 => Cover::Max,
            _ => Cover::Full,
        },
    };
    let (at, size) = (&win["at"], &win["size"]);
    let over = inside(island, num(&at[0]), num(&at[1]), num(&size[0]), num(&size[1]));
    Some(if over { kind } else { Cover::None })
}

/// `j/cursorpos`: `{"x": …, "y": …}`.
fn hypr_cursor(v: &Value) -> Option<(f64, f64)> {
    Some((v["x"].as_f64()?, v["y"].as_f64()?))
}

/// The focused window, anywhere in the tree (tiled or floating), if it's
/// fullscreen (on its output or global) over the island.
fn sway_covers(tree: &Value, island: (f64, f64)) -> Cover {
    fn focused(node: &Value) -> Option<&Value> {
        if node["focused"].as_bool() == Some(true) {
            return Some(node);
        }
        ["nodes", "floating_nodes"]
            .iter()
            .filter_map(|k| node[*k].as_array())
            .flatten()
            .find_map(focused)
    }
    let Some(f) = focused(tree) else { return Cover::None };
    let r = &f["rect"];
    let full = f["fullscreen_mode"].as_i64().unwrap_or(0) > 0
        && inside(island, num(&r["x"]), num(&r["y"]), num(&r["width"]), num(&r["height"]));
    if full { Cover::Full } else { Cover::None }
}

/// GET_OUTPUTS: the centre of the focused output.
fn sway_cursor(outputs: &Value) -> Option<(f64, f64)> {
    let o = outputs.as_array()?.iter().find(|o| o["focused"].as_bool() == Some(true))?;
    let r = &o["rect"];
    Some((num(&r["x"]) + num(&r["width"]) / 2.0, num(&r["y"]) + num(&r["height"]) / 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hyprland_fullscreen_or_maximized_over_the_island() {
        let island = (980.0, 5.0);
        let win = |full: Value, x: f64| json!({ "at": [x, 0], "size": [1920, 1080], "fullscreen": full });
        assert_eq!(hypr_covers(&win(json!(2), 0.0), island), Some(Cover::Full));
        assert_eq!(hypr_covers(&win(json!(3), 0.0), island), Some(Cover::Full));
        assert_eq!(hypr_covers(&win(json!(1), 0.0), island), Some(Cover::Max));
        assert_eq!(hypr_covers(&win(json!(true), 0.0), island), Some(Cover::Full));
        let mut old_max = win(json!(true), 0.0);
        old_max["fullscreenMode"] = json!(1);
        assert_eq!(hypr_covers(&old_max, island), Some(Cover::Max));
        assert_eq!(hypr_covers(&win(json!(0), 0.0), island), Some(Cover::None));
        assert_eq!(hypr_covers(&win(json!(false), 0.0), island), Some(Cover::None));
        // Fullscreen on the other monitor.
        assert_eq!(hypr_covers(&win(json!(2), 1920.0), island), Some(Cover::None));
        // Nothing focused.
        assert_eq!(hypr_covers(&json!({}), island), Some(Cover::None));
        assert_eq!(hypr_cursor(&json!({ "x": 2500, "y": 300 })), Some((2500.0, 300.0)));
    }

    fn tree(mode: i64, x: i64) -> Value {
        json!({ "nodes": [{ "type": "output", "nodes": [{ "type": "workspace",
            "nodes": [{ "focused": false, "fullscreen_mode": 0, "rect": { "x": 0, "y": 0, "width": 960, "height": 1080 } }],
            "floating_nodes": [{ "focused": true, "fullscreen_mode": mode,
                "rect": { "x": x, "y": 0, "width": 1920, "height": 1080 } }] }] }] })
    }

    #[test]
    fn sway_only_a_focused_fullscreen_window_over_the_island() {
        let island = (980.0, 5.0);
        assert_eq!(sway_covers(&tree(1, 0), island), Cover::Full);
        assert_eq!(sway_covers(&tree(2, 0), island), Cover::Full);
        assert_eq!(sway_covers(&tree(0, 0), island), Cover::None);
        assert_eq!(sway_covers(&tree(1, 1920), island), Cover::None);
        assert_eq!(sway_covers(&json!({ "nodes": [] }), island), Cover::None);
    }

    #[test]
    fn sway_cursor_is_the_focused_outputs_centre() {
        let outs = json!([
            { "name": "DP-1", "focused": false, "rect": { "x": 0, "y": 0, "width": 1920, "height": 1080 } },
            { "name": "HDMI-A-1", "focused": true, "rect": { "x": 1920, "y": 0, "width": 2560, "height": 1440 } },
        ]);
        assert_eq!(sway_cursor(&outs), Some((3200.0, 720.0)));
        assert_eq!(sway_cursor(&json!([])), None);
    }
}
