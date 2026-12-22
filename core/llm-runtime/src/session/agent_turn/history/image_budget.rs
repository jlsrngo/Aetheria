use serde_json::{json, Value};

pub const IMAGE_BUDGET_TRIGGER_BYTES: usize = 25 * 1024 * 1024;
pub const IMAGE_BUDGET_TARGET_BYTES: usize = 15 * 1024 * 1024;
pub const IMAGE_BUDGET_MAX_COUNT: usize = 16;
pub const IMAGE_BUDGET_TARGET_COUNT: usize = 14;

fn is_preview_vision_message(msg: &Value) -> bool {
    if msg.get("role").and_then(Value::as_str) != Some("user") {
        return false;
    }
    let Some(arr) = msg.get("content").and_then(Value::as_array) else {
        return false;
    };
    let mut has_inline_img = false;
    let mut mentions_preview = false;
    let mut mentions_ref_only = false;
    for part in arr {
        if part
            .pointer("/image_url/url")
            .and_then(Value::as_str)
            .is_some_and(|u| u.starts_with("data:image/"))
        {
            has_inline_img = true;
        } else if let Some(txt) = part.get("text").and_then(Value::as_str) {
            let lower = txt.to_ascii_lowercase();
            if lower.contains("preview_")
                || lower.contains("comparison_strip")
                || lower.contains("rig_studio")
            {
                mentions_preview = true;
            }
            if lower.contains("ref_scene_") || lower.contains("contact_sheet_") {
                mentions_ref_only = true;
            }
        }
    }
    has_inline_img && mentions_preview && !mentions_ref_only
}

fn is_filmstrip_batch_message(msg: &Value) -> bool {
    if msg.get("role").and_then(Value::as_str) != Some("user") {
        return false;
    }
    let Some(arr) = msg.get("content").and_then(Value::as_array) else {
        return false;
    };
    let mut has_inline_img = false;
    let mut mentions_filmstrip_batch = false;
    for part in arr {
        if part
            .pointer("/image_url/url")
            .and_then(Value::as_str)
            .is_some_and(|u| u.starts_with("data:image/"))
        {
            has_inline_img = true;
        } else if let Some(txt) = part.get("text").and_then(Value::as_str) {
            if txt.to_ascii_lowercase().contains("[filmstrip_batch") {
                mentions_filmstrip_batch = true;
            }
        }
    }
    has_inline_img && mentions_filmstrip_batch
}

pub fn count_active_inline_images(chat_messages: &[Value]) -> usize {
    let mut count = 0usize;
    for msg in chat_messages {
        if let Some(arr) = msg.get("content").and_then(Value::as_array) {
            for part in arr {
                if part
                    .pointer("/image_url/url")
                    .and_then(Value::as_str)
                    .is_some_and(|u| u.starts_with("data:image/"))
                {
                    count += 1;
                }
            }
        }
    }
    count
}

pub fn bound_inline_images_with_limits(
    chat_messages: &mut [Value],
    trigger_bytes: usize,
    target_bytes: usize,
) -> usize {
    bound_inline_images_with_count_and_bytes(
        chat_messages,
        trigger_bytes,
        target_bytes,
        usize::MAX,
        usize::MAX,
    )
}

pub fn bound_inline_images_with_count_and_bytes(
    chat_messages: &mut [Value],
    trigger_bytes: usize,
    target_bytes: usize,
    max_count: usize,
    target_count: usize,
) -> usize {
    let mut removed = 0usize;

    let preview_msg_indices: Vec<usize> = chat_messages
        .iter()
        .enumerate()
        .filter_map(|(idx, msg)| is_preview_vision_message(msg).then_some(idx))
        .collect();
    if preview_msg_indices.len() > 1 {
        for &old_idx in &preview_msg_indices[..preview_msg_indices.len() - 1] {
            if let Some(arr) = chat_messages
                .get_mut(old_idx)
                .and_then(|m| m.get_mut("content"))
                .and_then(|c| c.as_array_mut())
            {
                for part in arr.iter_mut() {
                    let is_img = part
                        .pointer("/image_url/url")
                        .and_then(Value::as_str)
                        .is_some_and(|u| u.starts_with("data:image/"));
                    if is_img {
                        *part = json!({
                            "type": "text",
                            "text": "[Superseded preview image removed; inspect the latest preview batch instead.]"
                        });
                        removed += 1;
                    }
                }
            }
        }
    }

    let filmstrip_msg_indices: Vec<usize> = chat_messages
        .iter()
        .enumerate()
        .filter_map(|(idx, msg)| is_filmstrip_batch_message(msg).then_some(idx))
        .collect();
    if filmstrip_msg_indices.len() > 1 && count_active_inline_images(chat_messages) > max_count {
        for &old_idx in &filmstrip_msg_indices[..filmstrip_msg_indices.len() - 1] {
            if let Some(arr) = chat_messages
                .get_mut(old_idx)
                .and_then(|m| m.get_mut("content"))
                .and_then(|c| c.as_array_mut())
            {
                for part in arr.iter_mut() {
                    let is_img = part
                        .pointer("/image_url/url")
                        .and_then(Value::as_str)
                        .is_some_and(|u| u.starts_with("data:image/"));
                    if is_img {
                        *part = json!({
                            "type": "text",
                            "text": "[Superseded filmstrip batch removed; call read_filmstrip again to revisit earlier sheets.]"
                        });
                        removed += 1;
                    }
                }
            }
        }
    }

    let mut kept: std::collections::VecDeque<(usize, usize, usize)> =
        std::collections::VecDeque::new();
    let mut kept_bytes: usize = 0;
    let mut remove_slots: Vec<(usize, usize)> = Vec::new();

    for (msg_idx, msg) in chat_messages.iter().enumerate() {
        if let Some(arr) = msg.get("content").and_then(|v| v.as_array()) {
            for (part_idx, part) in arr.iter().enumerate() {
                let img_len = part
                    .pointer("/image_url/url")
                    .and_then(|v| v.as_str())
                    .filter(|u| u.starts_with("data:image/"))
                    .map(|u| u.len())
                    .unwrap_or(0);
                if img_len == 0 {
                    continue;
                }
                kept.push_back((msg_idx, part_idx, img_len));
                kept_bytes += img_len;
                if kept_bytes > trigger_bytes || kept.len() > max_count {
                    while (kept_bytes > target_bytes || kept.len() > target_count) && kept.len() > 1
                    {
                        if let Some((old_m, old_p, old_len)) = kept.pop_front() {
                            kept_bytes = kept_bytes.saturating_sub(old_len);
                            remove_slots.push((old_m, old_p));
                        }
                    }
                    if kept_bytes > target_bytes && kept_bytes > trigger_bytes && kept.len() == 1 {
                        if let Some((old_m, old_p, old_len)) = kept.pop_front() {
                            kept_bytes = kept_bytes.saturating_sub(old_len);
                            remove_slots.push((old_m, old_p));
                        }
                    }
                }
            }
        }
    }

    for (msg_idx, part_idx) in remove_slots {
        if let Some(part) = chat_messages
            .get_mut(msg_idx)
            .and_then(|m| m.get_mut("content"))
            .and_then(|c| c.as_array_mut())
            .and_then(|arr| arr.get_mut(part_idx))
        {
            *part = json!({
                "type": "text",
                "text": "[This image was removed to keep the conversation within multimodal size limits.]"
            });
            removed += 1;
        }
    }
    removed
}

pub fn bound_inline_images(chat_messages: &mut [Value]) -> usize {
    bound_inline_images_with_count_and_bytes(
        chat_messages,
        IMAGE_BUDGET_TRIGGER_BYTES,
        IMAGE_BUDGET_TARGET_BYTES,
        IMAGE_BUDGET_MAX_COUNT,
        IMAGE_BUDGET_TARGET_COUNT,
    )
}
