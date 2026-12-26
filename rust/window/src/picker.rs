//! The system's own window to choose a file. It runs apart, so Kotsu keeps responding.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::Context;

use crate::ledger::Want;

/// The answer comes later; nothing comes if the person gives up.
pub fn browse(want: Want, name: String, ctx: &Context) -> Receiver<PathBuf> {
    let (send, receive) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let dialog = rfd::FileDialog::new().add_filter("Kotsu data", &["json"]);
        let chosen = match want {
            Want::Export => dialog
                .set_title("Export the data to")
                .set_file_name(name)
                .save_file(),
            Want::Import => dialog.set_title("Import the data from").pick_file(),
            Want::Compare => dialog.set_title("Compare the data with").pick_file(),
        };
        if let Some(path) = chosen {
            // Kotsu may have been closed meanwhile.
            let _ = send.send(path);
        }
        // Also when given up: the window wakes to see that there is no answer.
        drop(send);
        ctx.request_repaint();
    });
    receive
}
