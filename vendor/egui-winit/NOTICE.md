This is egui-winit 0.31.1, copied from the crates.io distribution, maintained upstream at https://github.com/emilk/egui/tree/0.31.1/crates/egui-winit . Upstream is licensed under MIT OR Apache-2.0; both license texts are included.

Local change: the native paste shortcut emits `egui::Event::Paste` even when the clipboard has no text. Zine then reads image clipboard data asynchronously. Previously, image-only clipboard contents caused the shortcut to disappear before reaching the application. No other upstream source changes are intended.
