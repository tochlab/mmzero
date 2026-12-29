use super::*;

#[test]
fn custom_emoji_keys_are_distinct_from_files_and_avatars() {
    let emoji = ImageKey::custom_emoji("same-id");
    assert_ne!(
        emoji.texture_name(),
        ImageKey::preview("same-id").texture_name()
    );
    assert_ne!(
        emoji.texture_name(),
        ImageKey::user_avatar("same-id").texture_name()
    );
    assert_eq!(
        FileVariant::CustomEmoji.path("same-id"),
        "emoji/same-id/image"
    );
    assert_eq!(FileVariant::CustomEmoji.byte_limit(), 8 * 1024 * 1024);
}

#[test]
fn emoji_decode_side_is_bounded() {
    assert_eq!(emoji_decode_side(1.0), 32);
    assert_eq!(emoji_decode_side(3.0), 96);
    assert_eq!(emoji_decode_side(10.0), 128);
}
