use super::cgb_lcd_rgb888;

#[test]
fn greys_stay_neutral_and_keep_their_order() {
    let mut previous = None;
    for level in 0..32_u16 {
        let [r, g, b] = cgb_lcd_rgb888(level | (level << 5) | (level << 10));
        assert_eq!((r, g), (g, b), "grey level {level} should stay neutral");
        assert!(previous.is_none_or(|previous| previous < r));
        previous = Some(r);
    }
    assert_eq!(cgb_lcd_rgb888(0x0000), [0, 0, 0]);
    assert_eq!(cgb_lcd_rgb888(0x7FFF), [244, 244, 244]);
}

#[test]
fn pure_primaries_leak_into_the_other_channels() {
    assert_eq!(cgb_lcd_rgb888(0x001F), [233, 86, 105]);
    assert_eq!(cgb_lcd_rgb888(0x03E0), [116, 201, 101]);
    assert_eq!(cgb_lcd_rgb888(0x7C00), [0, 130, 208]);
}

#[test]
fn the_unused_top_bit_is_ignored() {
    assert_eq!(cgb_lcd_rgb888(0x801F), cgb_lcd_rgb888(0x001F));
}
