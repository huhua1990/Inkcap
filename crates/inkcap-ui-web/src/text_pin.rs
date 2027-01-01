use serde::Deserialize;
use std::rc::Rc;
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoopWindowTarget,
    window::{Window, WindowBuilder, WindowId},
};
use wry::{WebView, WebViewBuilder};

const MIN_WIDTH: f64 = 288.0;
const MIN_HEIGHT: f64 = 164.0;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum TextPinIpc {
    Close,
    Copy { text: String },
    #[cfg(feature = "lan-share")]
    Share { text: String },
    Ask { text: String },
    SaveText { text: String },
    SaveImage { png: String },
}

pub struct TextPin {
    // Release the child view before its host.
    _view: WebView,
    window: Rc<Window>,
}

fn initialization(text: &str) -> Result<String, String> {
    // Keep clipboard data out of HTML parsing and WebView2's NavigateToString limit.
    let json = serde_json::to_string(text).map_err(|err| err.to_string())?;
    Ok(format!("window.pinOriginal = {json};"))
}

impl TextPin {
    pub fn open<T: 'static>(
        elwt: &EventLoopWindowTarget<T>,
        text: String,
        on_ipc: impl Fn(WindowId, TextPinIpc) + 'static,
    ) -> Result<Self, String> {
        let window = WindowBuilder::new()
            .with_title("Inkcap · 文字贴图")
            .with_inner_size(LogicalSize::new(460.0, 320.0))
            .with_min_inner_size(LogicalSize::new(MIN_WIDTH, MIN_HEIGHT))
            .with_decorations(false)
            .with_resizable(true)
            .with_always_on_top(true)
            .with_transparent(true)
            .with_visible(false)
            .build(elwt)
            .map_err(|err| err.to_string())?;
        let window = Rc::new(window);
        let host = Rc::downgrade(&window);
        let drag = Drag::default();
        let view = WebViewBuilder::new();
        #[cfg(feature = "lan-share")]
        let view = view.with_initialization_script(r#"
            window.addEventListener('DOMContentLoaded', () => {
                const share = document.createElement('button');
                share.textContent = '局域网互传全文…';
                share.onclick = () => post('share', {text:current()});
                byId('save').after(share);
            });
        "#);
        let view = view
            .with_transparent(true)
            .with_accept_first_mouse(true)
            .with_initialization_script(initialization(&text)?)
            .with_html(include_str!("assets/text_pin.html"))
            .with_navigation_handler(|url| url == "about:blank")
            .with_ipc_handler(move |request| {
                let Some(host) = host.upgrade() else { return };
                let body = request.body();
                if let Ok(message) = serde_json::from_str::<TextPinIpc>(body) {
                    on_ipc(host.id(), message);
                } else if let Ok(event) = serde_json::from_str::<Pointer>(body) {
                    drag.handle(&host, event);
                }
            })
            .build(window.as_ref())
            .map_err(|err| err.to_string())?;
        window.set_visible(true);
        Ok(Self {
            _view: view,
            window,
        })
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Pointer {
    Begin {
        edge: String,
    },
    #[cfg(not(windows))]
    Move {
        dx: f64,
        dy: f64,
    },
}

#[cfg(windows)]
#[derive(Default)]
struct Drag;

#[cfg(windows)]
impl Drag {
    fn handle(&self, window: &Window, Pointer::Begin { edge }: Pointer) {
        use tao::window::ResizeDirection::*;
        let direction = match edge.as_str() {
            "n" => North,
            "ne" => NorthEast,
            "e" => East,
            "se" => SouthEast,
            "s" => South,
            "sw" => SouthWest,
            "w" => West,
            "nw" => NorthWest,
            "" => {
                let _ = window.drag_window();
                return;
            }
            _ => return,
        };
        let _ = window.drag_resize_window(direction);
    }
}

// Tao does not implement drag_resize_window on macOS. Use the original frame
// throughout the gesture so clamping at a minimum size never moves the far edge.
#[cfg(not(windows))]
#[derive(Default)]
struct Drag(std::cell::RefCell<Option<Frame>>);

#[cfg(not(windows))]
struct Frame {
    edge: String,
    origin: tao::dpi::LogicalPosition<f64>,
    size: LogicalSize<f64>,
}

#[cfg(any(not(windows), test))]
fn resize_axis(start: f64, size: f64, delta: f64, near: bool, far: bool, min: f64) -> (f64, f64) {
    if near {
        let next = (size - delta).max(min);
        (start + size - next, next)
    } else if far {
        (start, (size + delta).max(min))
    } else {
        (start, size)
    }
}

#[cfg(not(windows))]
impl Drag {
    fn handle(&self, window: &Window, event: Pointer) {
        use tao::dpi::LogicalPosition;
        match event {
            Pointer::Begin { edge } => {
                let scale = window.scale_factor();
                self.0
                    .replace(window.outer_position().ok().map(|pos| Frame {
                        edge,
                        origin: pos.to_logical(scale),
                        size: window.inner_size().to_logical(scale),
                    }));
            }
            Pointer::Move { dx, dy } => {
                let frame = self.0.borrow();
                let Some(Frame { edge, origin, size }) = frame.as_ref() else {
                    return;
                };
                if edge.is_empty() {
                    window.set_outer_position(LogicalPosition::new(origin.x + dx, origin.y + dy));
                    return;
                }
                let (x, width) = resize_axis(
                    origin.x,
                    size.width,
                    dx,
                    edge.contains('w'),
                    edge.contains('e'),
                    MIN_WIDTH,
                );
                let (y, height) = resize_axis(
                    origin.y,
                    size.height,
                    dy,
                    edge.contains('n'),
                    edge.contains('s'),
                    MIN_HEIGHT,
                );
                window.set_inner_size(LogicalSize::new(width, height));
                window.set_outer_position(LogicalPosition::new(x, y));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_anchors_opposite_edge_even_on_negative_monitor() {
        assert_eq!(
            resize_axis(-500., 400., 200., true, false, 288.),
            (-388., 288.)
        );
        assert_eq!(resize_axis(20., 200., -90., false, true, 164.), (20., 164.));
        assert_eq!(resize_axis(20., 200., 90., false, false, 164.), (20., 200.));
    }

    #[test]
    fn sharing_current_text_requires_lan_share() {
        let message = serde_json::from_str::<TextPinIpc>(r#"{"action":"share","text":"编辑后全文"}"#);
        #[cfg(feature = "lan-share")]
        assert_eq!(message.unwrap(), TextPinIpc::Share { text: "编辑后全文".into() });
        #[cfg(not(feature = "lan-share"))]
        assert!(message.is_err());
    }

    #[test]
    fn initialization_round_trips_untrusted_long_text() {
        let text = "中文\r\n</script>\u{2028}\"; window.ipc.postMessage('x');\\\0".repeat(60000);
        let script = initialization(&text).unwrap();
        let literal = script
            .strip_prefix("window.pinOriginal = ")
            .unwrap()
            .strip_suffix(';')
            .unwrap();
        assert_eq!(serde_json::from_str::<String>(literal).unwrap(), text);
    }

    #[test]
    fn dispatch_keeps_window_gestures_private() {
        let parse = serde_json::from_str::<TextPinIpc>;
        assert_eq!(
            parse(r#"{"action":"saveImage","png":"YWJj"}"#).unwrap(),
            TextPinIpc::SaveImage { png: "YWJj".into() }
        );
        assert!(parse(r#"{"action":"begin","edge":"sw"}"#).is_err());
        assert!(parse(r#"{"action":"saveText"}"#).is_err());
    }
}
