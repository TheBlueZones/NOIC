use super::*;
use egui::{Event, Id, RawInput};

#[test]
fn composer_paste_long_text_folds_once_without_leaking_into_the_editor() {
    let ctx = Context::default();
    let input = Id::new("input-message");
    let code = "  SELECT '海浪';\n".repeat(230);
    let mut draft = Draft::default();
    let loader = Loader::new(&ctx);
    let _ = ctx.run(
        RawInput {
            events: vec![Event::Paste(code.clone())],
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ctx.memory_mut(|m| m.request_focus(input));
                draft
                    .add(&loader, Draft::collect_long_pastes(ctx), attachments::MAX_OUTPUT)
                    .unwrap();
                ui.add(TextEdit::multiline(&mut draft.text).id(input));
            });
        },
    );
    assert!(
        draft.text.is_empty(),
        "long paste should be an attachment, not an inline edit"
    );
    let body = draft.payload(false, false).unwrap();
    assert_eq!(body["text"].as_str().unwrap().matches(code.trim_end()).count(), 1);
}

#[test]
fn user_message_keeps_historical_images_in_order_without_a_placeholder() {
    let mut chat = Conversation::default();
    chat.restore(&json!({"history":[{"type":"user","text":"(see the image)","images":2,
                                    "pictures":["0004.jpg", "0006.png"]}]}));
    let Message::User(user) = &chat.messages[0] else {
        panic!()
    };
    assert_eq!(user.text, "");
    assert_eq!(user.pictures, ["0004.jpg", "0006.png"]);
}

fn encoded_image(format: image::ImageFormat) -> Vec<u8> {
    let mut seed = 17u32;
    let img = image::RgbImage::from_fn(210, 140, |_, _| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        image::Rgb([(seed >> 16) as u8, (seed >> 8) as u8, seed as u8])
    });
    let mut bytes = std::io::Cursor::new(vec![]);
    img.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

fn wait_for(files: &mut [Attachment]) {
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    for file in files {
        while file.result.is_none() {
            assert!(Instant::now() < deadline, "attachment timeout");
            file.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[test]
fn attachment_snapshot_preserves_bytes_and_documents_with_nested_markers() {
    use image::ImageFormat::{Png, Tiff};
    let loader = Loader::new(&Context::default());
    let mut draft = Draft::default();
    let original = encoded_image(Png);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("数据 表.txt");
    let text = "  甲\t乙\n【附件 · 内层 · 0 字节】\n";
    std::fs::write(&path, text).unwrap();
    draft
        .add(
            &loader,
            vec![
                Input::Bytes("a.png".into(), original.clone()),
                Input::File(path.clone()),
                Input::Bytes("b.tif".into(), encoded_image(Tiff)),
            ],
            attachments::MAX_OUTPUT,
        )
        .unwrap();
    assert!(draft.payload(false, false).is_err());
    wait_for(&mut draft.attachments);
    std::fs::write(path, "changed").unwrap();
    let body = draft.payload(true, false).unwrap();
    assert_eq!(body["images"][0]["data"], STANDARD.encode(&original));
    let converted = STANDARD.decode(body["images"][1]["data"].as_str().unwrap()).unwrap();
    assert_eq!(image::guess_format(&converted).unwrap(), Png);
    let prompt = clean_prompt(body["text"].as_str().unwrap());
    assert_eq!(attachments::split_text(prompt), ("", vec![("数据 表.txt", text)]));
    draft.attachments.remove(1);
    assert_eq!(draft.payload(true, false).unwrap()["text"], "");
    assert_eq!(draft.payload(false, true).unwrap()["mode"], "queue");
}

#[test]
fn images_fit_model_limit_and_errors_do_not_send_part_of_a_message() {
    let ctx = Context::default();
    let loader = Loader::new(&ctx);
    let mut draft = Draft {
        text: "keep this draft".into(),
        ..Default::default()
    };
    let bytes = encoded_image(image::ImageFormat::Png);
    assert!(bytes.len() > 20_000);
    draft
        .add(
            &loader,
            vec![
                Input::Bytes("large.png".into(), bytes),
                Input::Bytes("broken.jpg".into(), vec![0]),
            ],
            20_000,
        )
        .unwrap();
    wait_for(&mut draft.attachments);
    assert!(draft.payload(true, false).is_err());
    draft.attachments.pop();
    let image = draft.images().next().unwrap().clone();
    assert!(image.bytes.len() <= 20_000 && image.preview(&ctx).is_ok());
    assert!(draft.payload(true, false).is_ok());
    for _ in 0..attachments::MAX_IMAGES {
        draft.attachments.push(Attachment::from_photo(image.clone()));
    }
    assert!(draft.payload(true, false).is_err());
    draft.attachments.pop();
    assert_eq!(
        draft.payload(false, false).unwrap()["images"].as_array().unwrap().len(),
        8
    );
    assert_eq!(draft.text, "keep this draft");
}

#[test]
fn queued_picture_preview_uses_the_delivered_bytes_not_the_last_sent_draft() {
    let ctx = Context::default();
    let loader = Loader::new(&ctx);
    let mut album = Album::default();
    let data = encoded_image(image::ImageFormat::Png);
    let url = format!("data:image/png;base64,{}", STANDARD.encode(&data));
    let event = json!({"type":"user", "text":"(see the image)", "pics":[url], "images":1});
    album.incoming(&Conversation::default(), &event, &loader);
    let files = album.live.get_mut(&0).unwrap();
    wait_for(files);
    assert_eq!(files[0].image().unwrap().bytes.as_ref(), data);
}
