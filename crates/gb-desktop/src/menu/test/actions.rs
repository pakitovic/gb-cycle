use super::*;

#[test]
fn root_menu_exposes_quit_as_the_last_first_level_action() {
    let presentation = test_presentation();
    let mut menu = OverlayMenuState::default();
    menu.open(presentation);

    assert_eq!(menu.handle_input(MenuInput::Up, presentation), None);
    assert_eq!(
        menu.handle_input(MenuInput::Confirm, presentation),
        Some(MenuAction::Quit)
    );
}

#[test]
fn menu_panel_layout_centers_on_dmg_and_sgb_frames() {
    let dmg_layout = MenuPanelLayout::centered(160, 144, false);
    assert_eq!((dmg_layout.panel_x, dmg_layout.panel_y), (8, 6));

    let sgb_layout = MenuPanelLayout::centered(256, 224, false);
    assert_eq!((sgb_layout.panel_x, sgb_layout.panel_y), (56, 46));
    assert_eq!(
        sgb_layout.item_text_x,
        sgb_layout.panel_x + MENU_ITEM_TEXT_OFFSET_X
    );
    assert_eq!(
        sgb_layout.item_text_y,
        sgb_layout.panel_y + MENU_ITEM_AREA_TOP_OFFSET
    );
}

#[test]
fn untitled_menu_panel_uses_the_title_row_for_one_more_item() {
    let untitled = MenuPanelLayout::centered(160, 144, false);
    let titled = MenuPanelLayout::centered(160, 144, true);

    assert_eq!(untitled.visible_item_capacity, 9);
    assert_eq!(titled.visible_item_capacity, 8);
    assert_eq!(titled.item_text_y, untitled.item_text_y + MENU_ITEM_HEIGHT);
    assert_eq!(
        titled.scroll_indicator_bottom_y,
        untitled.scroll_indicator_bottom_y
    );
}
