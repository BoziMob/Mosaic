use super::*;
use crate::shell::tests::{click, frame, text_position};
use std::{cell::Cell, path::Path};

#[test]
fn flash_review_shows_the_exact_image_and_drive_and_requires_a_button_press() {
    let ctx = egui::Context::default();
    let image = Path::new("/project/build/artifacts/base/raspberrypi4-64/dev/mosaic.wic.bz2");
    let card = "Fixture Reader (/dev/fixture, 32.00 GiB)";
    let choice = Cell::new(None);
    let draw = |ctx: &egui::Context| choice.set(review_dialog(ctx, image, 4096, card));

    frame(&ctx, vec![], draw);
    let result = frame(&ctx, vec![], draw);
    text_position(&result, image.to_str().unwrap());
    text_position(&result, card);
    text_position(&result, "4096 bytes after decompression");
    text_position(&result, "All data on the selected drive will be erased.");
    assert_eq!(choice.get(), None);

    click(&ctx, text_position(&result, "Back"), draw);
    assert_eq!(choice.get(), Some(false));

    let result = frame(&ctx, vec![], draw);
    click(&ctx, text_position(&result, "Erase and Flash"), draw);
    assert_eq!(choice.get(), Some(true));
}

#[test]
fn cancelling_with_modified_media_keeps_the_partial_write_warning() {
    let ctx = egui::Context::default();
    let choice = Cell::new(None);
    let draw = |ctx: &egui::Context| choice.set(stop_dialog(ctx, false, true));

    frame(&ctx, vec![], draw);
    let result = frame(&ctx, vec![], draw);
    text_position(
        &result,
        "Stopping the flash can leave the SD card partially written and unbootable.",
    );
    click(&ctx, text_position(&result, "Stop Flashing"), draw);
    assert_eq!(choice.get(), Some(true));

    let result = frame(&ctx, vec![], |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            show_result(
                ui,
                &Err(FlashFailure {
                    message: "Fixture interrupted write".into(),
                    cancelled: true,
                    media_may_be_modified: true,
                }),
                false,
            );
        });
    });
    text_position(&result, "Flash cancelled");
    text_position(&result, "Fixture interrupted write");
    text_position(&result, INTERRUPTED_MEDIA);
}
