#![cfg(all(any(windows, target_os = "linux"), debug_assertions))]

#[path = "ui_shots/fixtures.rs"]
mod fixtures;

use std::{
    cell::Cell,
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use exile_app::{
    overlay::{OverlayRoot, WindowTheme, settings_rect},
    session::{NoticeAction, NoticeLevel, UiNotice},
    ui::{
        DebugPanel, GuidePanel,
        acquire_popup::AcquireView,
        cheatsheets::CheatSheetView,
        essence_table::EssenceTableView,
        fonts,
        gem_cut::GemCutView,
        gem_links::GemLinksView,
        guide_hint::{GuideHintPictures, LayoutRequest},
        guide_select::{self, GuideSelect},
        icon_set::IconSet,
        item_menu::{ItemMenuWindow, mod_rows},
        map_info::{MapInfoView, MapRollThresholds},
        map_tracker::{LOG_PAUSED, MapTrackerView},
        menu_widget::{MenuWidget, WidgetActive, WidgetModules},
        pob_notes::PobNotesView,
        search_menu::{self, MenuRow, SearchMenu},
        settings_window::{SettingsSection, SettingsStore, SettingsWindow},
        startup_window::{StartupState, StartupWindow},
        theme::{self, Theme},
        toast::{NoticeQueue, NoticeView},
    },
};
use exile_core::{
    cheatsheets::SheetTab,
    geometry::PhysicalSize,
    lab::{Compass, Room, Tracker},
    layouts::{LayoutPick, ZoneFile, zone_files},
    log::LogEvent,
    rune_ninja::{PriceIndex, PricedRow, evaluate_rewards, parse_reward_line},
    settings::{DisplaySettings, Hotkey, SettingKey, Settings, ThemePreset},
    stash_ninja::{
        Unit,
        view::{Badge, BookmarkPanel, BookmarkRow, Detail, Frame, ProfileCell, Rect, TabButton},
    },
};
#[cfg(windows)]
use exile_platform::window as native_window;
use gpui::{
    App, AppContext as _, AsyncApp, Context, Entity, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Render, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, Window, WindowBackgroundAppearance, WindowKind, WindowOptions, point, px,
};

const FONT_SIZE: u8 = 14;

fn set_display_scale(cx: &mut VisualTestContext, (width, height): (u32, u32), percent: u16) {
    // 모니터를 옮겨도 앱 창은 물리 크기를 유지한다.
    let scale = f32::from(percent) / 100.;
    let logical = gpui::size(
        theme::px(width as f32, scale),
        theme::px(height as f32, scale),
    );
    cx.simulate_scale_factor_change(scale);
    cx.simulate_resize(logical);
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), scale);
        assert_eq!(window.viewport_size(), logical);
    });
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let position = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing click target {selector}"))
        .center();
    cx.update(|window, cx| dispatch_click(window, cx, position));
    cx.run_until_parked_with_frame();
}

fn scroll_down(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let size = window.viewport_size();
        scroll_to_end(window, cx, point(size.width * 0.6, size.height * 0.5));
    });
    cx.run_until_parked_with_frame();
}

fn scroll_to_end(window: &mut Window, cx: &mut App, position: gpui::Point<gpui::Pixels>) {
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-5000.))),
            ..Default::default()
        }),
        cx,
    );
}

fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    let position = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing click target {selector}"))
        .center();
    cx.update(|window, cx| dispatch_button(window, cx, position, MouseButton::Right));
    cx.run_until_parked_with_frame();
}

fn dispatch_click(window: &mut Window, cx: &mut App, position: gpui::Point<gpui::Pixels>) {
    dispatch_button(window, cx, position, MouseButton::Left);
}

fn dispatch_button(
    window: &mut Window,
    cx: &mut App,
    position: gpui::Point<gpui::Pixels>,
    button: MouseButton,
) {
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent::default()), cx);
    window.draw(cx).clear(cx);
}
const SETTINGS: [SettingsSection; 14] = [
    SettingsSection::General,
    SettingsSection::Hotkeys,
    SettingsSection::Advanced,
    SettingsSection::Guide,
    SettingsSection::MapInfo,
    SettingsSection::MapTracker,
    SettingsSection::MapEvents,
    SettingsSection::CheatSheets,
    SettingsSection::Anoints,
    SettingsSection::StashNinja,
    SettingsSection::Memo,
    SettingsSection::Alarm,
    SettingsSection::ChatMacros,
    SettingsSection::SearchStrings,
];

#[test]
#[ignore = "captures GPUI windows via tools/ui-shots.ps1 or tools/ui-shots.sh"]
fn capture_ui() -> Result<()> {
    let out = std::env::var_os("EXILE_GPUI_UI_SHOTS").context("EXILE_GPUI_UI_SHOTS is required")?;
    let out = std::path::absolute(out)?;
    std::fs::create_dir_all(&out)?;
    let only = match std::env::var("EXILE_GPUI_UI_SHOTS_ONLY") {
        Ok(names) => names
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| name.strip_suffix(".png").unwrap_or(name).to_owned())
            .collect(),
        Err(std::env::VarError::NotPresent) => BTreeSet::new(),
        Err(error) => return Err(error.into()),
    };
    let home = match std::env::var_os("EXILE_GPUI_HOME") {
        Some(path) => tempfile::tempdir_in(path)?,
        None => tempfile::tempdir()?,
    };
    let search_list = home.path().join("search_strings.toml");
    std::fs::write(&search_list, fixtures::SEARCH_LIST)?;
    // 주석이 없는 파일은 고치는 대로 저장하므로 저장 버튼이 없다.
    let plain_list = home.path().join("search_plain.toml");
    std::fs::write(
        &plain_list,
        exile_core::search_strings::SearchStrings::parse(&search_list, fixtures::SEARCH_LIST)
            .map_err(|error| anyhow!("{error:?}"))?
            .to_toml(),
    )?;
    let condition_list = home.path().join("search_conditions.toml");
    let layouts = layout_fixture(home.path())?;
    draw_travel_icons(home.path())?;
    std::fs::write(&condition_list, fixtures::SEARCH_CONDITIONS)?;
    let condition_list_path = condition_list.clone();
    let user_sheets = home.path().join("cheatsheets");
    std::fs::create_dir_all(&user_sheets)?;
    sample_sheet_picture().save(user_sheets.join("붙여넣기 01.png"))?;
    image::RgbaImage::from_pixel(8, 8, image::Rgba([40, 40, 40, 255]))
        .save(user_sheets.join("유물 시세.png"))?;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let mut base = Settings::default();
    base.ui.font_size = FONT_SIZE;
    base.ui.font_family = "Pretendard".into();
    base.hotkeys.universal = Some(Hotkey::parse("Ctrl+F3")?);
    base.chat_macros.groups[0].commands.truncate(3);
    base.map_events.enabled = true;
    base.map_events.hideout = true;
    base.map_events.graftblood = true;
    base.chat_macros
        .groups
        .push(exile_core::chat_macros::ChatGroup {
            name: "사용자".into(),
            key: None,
            commands: vec!["/exit".into()],
            ..Default::default()
        });
    let model = fixtures::session(&fixtures, &base)?;
    let optional_model = fixtures::optional_guide(&fixtures, &base)?;
    let xp_models = [("guide-panel-xp-safe", 8), ("guide-panel-xp-penalty", 15)]
        .into_iter()
        .map(|(name, level)| {
            let mut model = fixtures::session(&fixtures, &base)?;
            model.session.apply_log(
                &LogEvent::AreaGenerated {
                    area: "SyntheticCombatArea".into(),
                    level,
                    seed: None,
                },
                0,
            );
            Ok((name, model))
        })
        .collect::<Result<Vec<_>>>()?;
    let tracked_model = {
        let mut model = fixtures::session(&fixtures, &base)?;
        let slot = model.session.active_slot();
        let other = model
            .session
            .add_slot()
            .map_err(|notice| anyhow!(notice.text))?;
        model
            .session
            .track_character(other, "견본둘")
            .map_err(|notice| anyhow!(notice.text))?;
        model
            .session
            .select_slot(slot)
            .map_err(|notice| anyhow!(notice.text))?;
        for character in ["지나가던이", "견본셋"] {
            model.session.apply_log(
                &LogEvent::LevelUp {
                    character: character.into(),
                    level: 12,
                },
                0,
            );
        }
        model
    };
    let long_names_model = {
        let mut model = fixtures::session(&fixtures, &base)?;
        let slot = model.session.active_slot();
        let long = "끝까지 다 보이지 않는 긴 견본 이름 ".repeat(6);
        model
            .session
            .track_character(slot, &long)
            .and_then(|()| model.session.rename_slot(slot, &long))
            .map_err(|notice| anyhow!(notice.text))?;
        model
    };
    let no_pob_model = {
        let mut model = fixtures::session(&fixtures, &base)?;
        model
            .session
            .add_slot()
            .map_err(|notice| anyhow!(notice.text))?;
        model
    };
    let mut timed = base.clone();
    timed.guide.campaign_timer = true;
    let timer_model = fixtures::session(&fixtures, &timed)?;
    let mut paused_model = fixtures::session(&fixtures, &timed)?;
    for (slot, name) in [(1, "번개 화살 레인저"), (2, "맹독성 비 레인저")] {
        paused_model
            .session
            .rename_slot(slot, name)
            .map_err(|notice| anyhow!(notice.text))?;
    }
    paused_model.session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    let timeline_model = fixtures::timeline_guide(&fixtures, &timed)?;
    #[cfg(windows)]
    let work = {
        exile_platform::dpi::enable_per_monitor_v2()?;
        native_window::settings_work_area(None)?.0
    };
    #[cfg(not(windows))]
    let work = exile_core::geometry::PhysicalRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let settings_content = SettingsWindow::content_size(FONT_SIZE);
    ensure!(
        settings_content == (780, 680),
        "expected a 780×680 settings window, got {settings_content:?}",
    );
    let rect = settings_rect(work, settings_content, None);
    let settings_size = (rect.width, rect.height);
    let result = Rc::new(Cell::new(None));
    let finished = result.clone();
    let start = move |cx: &mut App, bounds_context| {
        let mut gallery = Gallery {
            out,
            bounds_context,
            filtering: !only.is_empty(),
            only,
            failed: 0,
        };
        fonts::register_bundled(cx).expect("갤러리에 내장 글꼴 등록");
        let fonts = cx.text_system().all_font_names();
        let theme = fonts::resolve_theme(&base.ui, &fonts);
        assert_eq!(theme.font_family.as_str(), base.ui.font_family);
        cx.set_global(theme);
        // 시험용 팩에는 그림이 없다.
        cx.set_global(IconSet::load(home.path()));
        let model = cx.new(|_| model);
        let plain_settings = cx.new(|_| {
            SettingsStore::new(
                base.clone(),
                home.path().join("settings.toml"),
                plain_list,
                |_| Ok(()),
            )
        });
        let condition_settings = cx.new(|_| {
            SettingsStore::new(
                base.clone(),
                home.path().join("settings.toml"),
                condition_list,
                |_| Ok(()),
            )
        });
        let mut all_off = base.clone();
        for enabled in [
            &mut all_off.guide.enabled,
            &mut all_off.map_info.enabled,
            &mut all_off.map_tracker.enabled,
            &mut all_off.map_events.enabled,
            &mut all_off.cheatsheets.enabled,
            &mut all_off.anoints.enabled,
            &mut all_off.search_strings.enabled,
            &mut all_off.stash_ninja.enabled,
            &mut all_off.qol.notepad_enabled,
            &mut all_off.qol.alarm_enabled,
            &mut all_off.chat_macros.enabled,
        ] {
            *enabled = false;
        }
        let off_settings = cx.new(|_| {
            SettingsStore::new(
                all_off,
                home.path().join("settings.toml"),
                search_list.clone(),
                |_| Ok(()),
            )
        });
        let mut recall = base.clone();
        recall.hotkeys.map_info_recall = Hotkey::parse("F2").ok();
        let recall_settings = cx.new(|_| {
            SettingsStore::new(
                recall,
                home.path().join("settings.toml"),
                search_list.clone(),
                |_| Ok(()),
            )
        });
        let [window_settings, large_window_settings] = [base.ui.font_size, 48].map(|size| {
            cx.new(|_| {
                use exile_core::settings::OverlayKind;
                let mut windows = base.clone();
                windows.ui.font_size = size;
                windows
                    .ui
                    .overlay_font_sizes
                    .set(OverlayKind::Notepad, Some(16));
                windows
                    .ui
                    .overlay_opacities
                    .set(OverlayKind::MapInfo, Some(80));
                windows
                    .ui
                    .overlay_opacities
                    .set(OverlayKind::PriceCheck, Some(90));
                SettingsStore::new(
                    windows,
                    home.path().join("settings.toml"),
                    search_list.clone(),
                    |_| Ok(()),
                )
            })
        });
        let mut reference = base.clone();
        reference.map_events.enabled = false;
        reference.qol.alarm_enabled = false;
        for group in &mut reference.chat_macros.groups {
            group.key = None;
        }
        let mut reference_dark = reference.clone();
        reference_dark.ui.theme_preset = ThemePreset::Obsidian;
        let mut large = base.clone();
        large.ui.font_size = 48;
        let mut obsidian = base.clone();
        obsidian.ui.theme_preset = ThemePreset::Obsidian;
        let mut translucent = base.clone();
        translucent.ui.overlay_opacity = 60;
        let mut custom = base.clone();
        let tracker = exile_core::settings::OverlayKind::MapTracker;
        custom.ui.overlay_opacities.set(tracker, Some(77));
        custom.ui.overlay_font_sizes.set(tracker, Some(22));
        let [
            reference_settings,
            reference_dark_settings,
            large_settings,
            obsidian_settings,
            translucent_settings,
            custom_settings,
        ] = [
            reference,
            reference_dark,
            large,
            obsidian,
            translucent,
            custom,
        ]
        .map(|values| {
            cx.new(|_| {
                SettingsStore::new(
                    values,
                    home.path().join("settings.toml"),
                    search_list.clone(),
                    |_| Ok(()),
                )
            })
        });
        let settings = cx.new(|_| {
            SettingsStore::new(base, home.path().join("settings.toml"), search_list, |_| {
                Ok(())
            })
        });
        cx.spawn(async move |cx| {
            let _home = home;
            let menu = |alarm| {
                MenuWidget::new(WidgetModules {
                    guide: true,
                    notepad: true,
                    alarm,
                    cheatsheets: true,
                    anoints: Some(exile_core::game::Game::Poe1),
                    map_tracker: true,
                }, WidgetActive {
                    guide: true,
                    map_tracker: true,
                    ..Default::default()
                })
            };
            gallery
                .shot(cx, "menu-widget", MenuWidget::physical_size(FONT_SIZE), |_, _| menu(true))
                .await;
            gallery
                .shot(cx, "menu-widget-mock", MenuWidget::physical_size(FONT_SIZE), |_, _| menu(false))
                .await;
            for (name, parent, child) in [
                ("menu-widget-settings", "설정", "재시작"),
                ("menu-widget-guide", "액트 가이드", "슬롯 선택"),
            ] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        MenuWidget::physical_size(FONT_SIZE),
                        |_, _| menu(true),
                        |_, cx| {
                            right_click(cx, parent);
                            assert!(cx.debug_bounds(child).is_some(), "{name}");
                        },
                    )
                    .await;
            }
            let default_theme = cx.update(|cx| cx.global::<Theme>().clone());
            for (font_size, scales) in [
                (8, &[100, 125, 150][..]),
                (FONT_SIZE, &[150]),
                (28, &[100, 150]),
                (48, &[100, 125, 150]),
            ] {
                let size = MenuWidget::physical_size(font_size);
                for &percent in scales {
                    let name = format!("menu-widget-{font_size}px-{percent}");
                    gallery
                        .interactive_shot(
                            cx,
                            &name,
                            size,
                            |_, cx| {
                                let ui = DisplaySettings { font_size, ..Default::default() };
                                cx.set_global(Theme::new(default_theme.font_family.clone(), &ui));
                                menu(true)
                            },
                            |_, cx| set_display_scale(cx, size, percent),
                        )
                        .await;
                }
            }
            for percent in [125, 150] {
                gallery.interactive_shot(
                    cx, &format!("settings-mock-carbon-{percent}"), settings_size,
                    |window, cx| {
                        cx.set_global(default_theme.clone());
                        SettingsWindow::new(reference_settings.clone(), model.clone(), fonts.clone(), SettingsSection::General, window, cx)
                    },
                    |_, cx| set_display_scale(cx, settings_size, percent),
                ).await;
            }
            for (name, store) in [
                ("settings-mock-carbon", reference_settings),
                ("settings-mock-obsidian", reference_dark_settings),
                ("settings-obsidian", obsidian_settings),
                ("settings-home-60", translucent_settings),
                ("settings-home-override", custom_settings),
            ] {
                gallery
                    .shot(cx, name, settings_size, |window, cx| {
                        let theme = Theme::new(default_theme.font_family.clone(), &store.read(cx).live().ui);
                        cx.set_global(theme);
                        SettingsWindow::new(
                            store,
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::General,
                            window,
                            cx,
                        )
                    })
                    .await;
            }
            let laptop = exile_core::geometry::PhysicalRect {
                x: 0,
                y: 0,
                width: 1366,
                height: 768,
            };
            let large_rect = settings_rect(laptop, SettingsWindow::content_size(48), None);
            gallery.shot(cx, "settings-windows-48px-1152", (1152, 768), |window, cx| {
                let ui = &large_window_settings.read(cx).live().ui;
                let theme = Theme::new(default_theme.font_family.clone(), ui);
                cx.set_global(theme);
                SettingsWindow::new(large_window_settings, model.clone(), fonts.clone(), SettingsSection::Windows, window, cx)
            }).await;
            for (name, target) in [
                ("settings-home-48px-1366", None),
                ("settings-home-preview-48px-1366", Some("settings-map-preview")),
                ("settings-home-end-48px-1366", Some("settings-section-windows")),
            ] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        (large_rect.width, large_rect.height),
                        |window, cx| {
                            let ui = &large_settings.read(cx).live().ui;
                            let large_theme = Theme::new(default_theme.font_family.clone(), ui);
                            cx.set_global(large_theme);
                            SettingsWindow::new(
                                large_settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                SettingsSection::General,
                                window,
                                cx,
                            )
                        },
                        move |_, cx| {
                            if let Some(selector) = target {
                                let page = cx.debug_bounds("settings-content-scrollbar").unwrap();
                                let at = cx.debug_bounds(selector).unwrap().center();
                                cx.update(|window, cx| {
                                    window.dispatch_event(
                                        PlatformInput::Scroll(ScrollEvent {
                                            position: point(at.x, page.center().y),
                                            delta: ScrollDelta::Pixels(point(px(0.), page.center().y - at.y)),
                                            ..Default::default()
                                        }),
                                        cx,
                                    );
                                });
                            }
                        },
                    )
                    .await;
            }
            for preset in ThemePreset::ALL {
                let name = format!("map-tracker-{}-60", preset.token());
                gallery
                    .shot(cx, &name, (432, 440), |_, cx| {
                        let ui = DisplaySettings {
                            theme_preset: preset,
                            font_size: FONT_SIZE,
                            overlay_opacity: 60,
                            ..Default::default()
                        };
                        cx.set_global(Theme::new(default_theme.font_family.clone(), &ui));
                        MapTrackerView::new(fixtures::map_tracker())
                    })
                    .await;
            }
            let tracker_rect = exile_app::ui::map_tracker::panel_rect(laptop, 48);
            gallery
                .interactive_shot(
                    cx,
                    "map-tracker-48px-1366",
                    (tracker_rect.width, tracker_rect.height),
                    |_, cx| {
                        let ui = DisplaySettings { font_size: 48, ..Default::default() };
                        cx.set_global(Theme::new(default_theme.font_family.clone(), &ui));
                        MapTrackerView::new(fixtures::map_tracker())
                    },
                    |_, cx| {
                        let panel = cx.debug_bounds("map-tracker-panel").unwrap();
                        let footer = cx.debug_bounds("map-tracker-actions").unwrap();
                        let first = cx.debug_bounds("map-tracker-run-0").unwrap();
                        assert!(footer.bottom() <= panel.bottom(), "{footer:?} {panel:?}");
                        assert!(first.bottom() <= footer.top(), "{first:?} {footer:?}");
                    },
                )
                .await;
            cx.update(|cx| cx.set_global(default_theme));
            for section in SETTINGS {
                let name = format!("settings-{}", section.token());
                let open = |window: &mut Window, cx: &mut Context<SettingsWindow>| {
                    SettingsWindow::new(
                        settings.clone(),
                        model.clone(),
                        fonts.clone(),
                        section,
                        window,
                        cx,
                    )
                };
                gallery.shot(cx, &name, settings_size, open).await;
                if section == SettingsSection::General {
                    for percent in [125, 150] {
                        gallery
                            .interactive_shot(
                                cx,
                                &format!("{name}-{percent}"),
                                settings_size,
                                open,
                                |_, cx| set_display_scale(cx, settings_size, percent),
                            )
                            .await;
                    }
                }
            }
            for section in [
                SettingsSection::General,
                SettingsSection::Hotkeys,
                SettingsSection::Guide,
                SettingsSection::MapInfo,
                SettingsSection::MapTracker,
                SettingsSection::MapEvents,
                SettingsSection::CheatSheets,
                SettingsSection::Anoints,
                SettingsSection::StashNinja,
                SettingsSection::Memo,
                SettingsSection::Alarm,
                SettingsSection::ChatMacros,
                SettingsSection::SearchStrings,
            ] {
                let name = format!("settings-{}-off", section.token());
                gallery
                    .shot(cx, &name, settings_size, |window, cx| {
                        SettingsWindow::new(
                            off_settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            section,
                            window,
                            cx,
                        )
                    })
                    .await;
            }
            for (name, section, target) in [
                ("settings-advanced-executable-hover", SettingsSection::Advanced, "settings-game_exe_names-0"),
                ("settings-opacity-hover", SettingsSection::General, "settings-overlay-opacity-slider"),
                ("settings-layout-hover", SettingsSection::Guide, "settings-layout_scale-thumb"),
                ("settings-hint-hover", SettingsSection::Guide, "settings-hint_scale-slider"),
                ("settings-memo-color", SettingsSection::Memo, "qol-bg-color-other"),
                (
                    "settings-hotkeys-omni",
                    SettingsSection::Hotkeys,
                    "settings-omni-guide:false",
                ),
                ("settings-alarm-deleted", SettingsSection::Alarm, "qol-delete-timer-secs-300"),
                (
                    "settings-chat-macros-deleted",
                    SettingsSection::ChatMacros,
                    "settings-chat-group-0-cmd-1-delete",
                ),
                (
                    "settings-menu-chat-group",
                    SettingsSection::ChatMacros,
                    "settings-chat-group-0-name",
                ),
                ("settings-menu-preset", SettingsSection::MapInfo, "settings-preset-map-chip-default"),
                (
                    "settings-search-deleted",
                    SettingsSection::SearchStrings,
                    "search-string-0-delete",
                ),
                ("settings-menu-search-item", SettingsSection::SearchStrings, "search-list-0-entry-0"),
                ("settings-menu-note-tab", SettingsSection::Memo, "qol-tab-0"),
            ] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                section,
                                window,
                                cx,
                            )
                        },
                        move |_, cx| {
                            if name.ends_with("-hover") {
                                if section == SettingsSection::Guide {
                                    click(cx, "settings-guide-tab-general");
                                    scroll_down(cx);
                                }
                                let position = cx.debug_bounds(target).unwrap().center();
                                cx.update(|window, cx| {
                                    window.dispatch_event(
                                        PlatformInput::MouseMove(MouseMoveEvent {
                                            position,
                                            ..Default::default()
                                        }),
                                        cx,
                                    );
                                });
                            } else if name.starts_with("settings-menu-") {
                                right_click(cx, target);
                            } else {
                                if name == "settings-search-deleted" {
                                    click(cx, "search-list-0-entry-0");
                                }
                                click(cx, target);
                            }
                        },
                    )
                    .await;
            }
            gallery
                .prepared_shot(
                    cx,
                    "settings-apply-band",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::Advanced,
                            window,
                            cx,
                        )
                    },
                    |view, _, cx| {
                        for (key, text) in [
                            (SettingKey::DatapackDir, r"D:\PoE\datapack"),
                            (SettingKey::CopyWaitMs, "99999"),
                        ] {
                            let input = view.read(cx).edit_input(key).unwrap().clone();
                            input.update(cx, |input, cx| input.set_text(text, cx));
                        }
                    },
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-map-run-edit",
                    settings_size,
                    |window, cx| {
                        let mut snapshot = fixtures::map_tracker();
                        snapshot.recent_runs.truncate(3);
                        cx.set_global(exile_app::ui::map_tracker::MapDisplay {
                            enabled: true,
                            notes_writable: true,
                            snapshot: snapshot.into(),
                        });
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::MapTracker,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        click(cx, "settings-map-run-edit-0");
                        click(cx, "settings-map-run-input");
                    },
                )
                .await;
            cx.update(|cx| cx.set_global(exile_app::ui::map_tracker::MapDisplay::default()));
            gallery
                .shot(cx, "settings-memo-note", settings_size, |window, cx| {
                    use exile_app::ui::notepad::QolModel;
                    let qol = cx.new(|_| {
                        let mut model = QolModel::default();
                        model.notes.rename_tab("액트 진행");
                        model.notes.set_tab_background(Some(0x14264D));
                        let mut body = exile_core::colored_text::ColoredText::from(
                            "1막: 이동 속도 장화부터 챙기기\n\n보스 전에 불 저항 확인하고, 물약 세 칸을 생명력으로 바꾼 뒤 포탈을 미리 열어 두기. 죽으면 바로 다시 들어가지 말고 저항부터 다시 보기\n#\n2막: 도적 세 명 모두 처치",
                        );
                        for (word, rgb) in [("불 저항", 0xFF5555), ("도적", 0xFFE04D)] {
                            let start = body.text().find(word).unwrap();
                            body.set_color(start..start + word.len(), Some(rgb));
                        }
                        model.notes.set_body(body);
                        model
                    });
                    SettingsWindow::new(
                        settings.clone(),
                        model.clone(),
                        fonts.clone(),
                        SettingsSection::Memo,
                        window,
                        cx,
                    )
                    .with_qol(qol, window, cx)
                })
                .await;
            gallery
                .shot(cx, "settings-search-plain", settings_size, |window, cx| {
                    SettingsWindow::new(
                        plain_settings.clone(),
                        model.clone(),
                        fonts.clone(),
                        SettingsSection::SearchStrings,
                        window,
                        cx,
                    )
                })
                .await;
            for (name, target) in [
                ("settings-search-conditions", None),
                (
                    "settings-search-conditions-picker",
                    Some("search-condition-1-previous-add"),
                ),
                (
                    "settings-search-conditions-towns",
                    Some("search-condition-0-town-add"),
                ),
                (
                    "settings-search-conditions-deleted",
                    Some("search-condition-0-delete"),
                ),
            ] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                condition_settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                SettingsSection::SearchStrings,
                                window,
                                cx,
                            )
                        },
                        move |_, cx| {
                            click(cx, "search-list-0-entry-0");
                            if let Some(target) = target {
                                click(cx, target);
                            }
                        },
                    )
                    .await;
            }
            for (name, target, press) in [
                ("settings-search-number", "search-list-0-entry-2", None),
                ("settings-search-entry", "search-list-0-entry-0", None),
                ("settings-search-add-list", "search-add-list", None),
                ("settings-search-list", "search-list-1", None),
                ("settings-search-universal-key", "settings-universal", None),
                (
                    "settings-search-universal-key-conflict",
                    "settings-universal",
                    Some("f3"),
                ),
            ] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                SettingsSection::SearchStrings,
                                window,
                                cx,
                            )
                        },
                        move |_, cx| {
                            click(cx, target);
                            if let Some(press) = press {
                                cx.simulate_keystrokes(press);
                            }
                        },
                    )
                    .await;
            }
            for (name, entry, value) in [
                ("settings-search-too-long", "search-list-0-entry-0", "가".repeat(251)),
                ("settings-search-number-too-long", "search-list-0-entry-2", "가".repeat(251) + "{n}"),
            ] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                SettingsSection::SearchStrings,
                                window,
                                cx,
                            )
                        },
                        move |_, cx| {
                            click(cx, entry);
                            let field = if cx.debug_bounds("search-template").is_some() {
                                "search-template"
                            } else {
                                click(cx, "search-add-string");
                                "search-string-input-0"
                            };
                            click(cx, field);
                            cx.simulate_keystrokes("ctrl-a");
                            cx.simulate_input(&value);
                            cx.run_until_parked_with_frame();
                            assert!(cx.debug_bounds("input-warning").is_some());
                        },
                    )
                    .await;
            }
            let saved = exile_core::search_strings::SearchStrings::parse(
                &condition_list_path,
                fixtures::SEARCH_CONDITIONS,
            )
            .expect("검색 조건 고정 자료");
            gallery
                .prepared_shot(
                    cx,
                    "settings-search-calibration-test",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            condition_settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::SearchStrings,
                            window,
                            cx,
                        )
                    },
                    move |view, _, cx| {
                        let (templates, context) = fixtures::calibration_templates("vendor");
                        view.update(cx, |view, cx| {
                            view.select_search_list(0, cx);
                            view.update_search_calibration(
                                &saved,
                                &templates,
                                true,
                                true,
                                Some(&context),
                                cx,
                            );
                            view.set_calibration_test(
                                "vendor".into(),
                                exile_app::ui::settings_window::CalibrationTestResult::Found,
                                cx,
                            );
                        });
                    },
                )
                .await;
            for (name, menu) in [("settings-general-windows", false), ("settings-general-window-add", true)] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                window_settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                SettingsSection::Windows,
                                window,
                                cx,
                            )
                        },
                        move |_, cx| {
                            scroll_down(cx);
                            click(cx, "settings-window-add");
                            if !menu {
                                click(cx, "settings-menu-add-window-anoints");
                                scroll_down(cx);
                            }
                        },
                    )
                    .await;
            }
            gallery
                .interactive_shot(
                    cx,
                    "settings-map-info-preset",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::MapInfo,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        click(cx, "settings-preset-map-new");
                        click(cx, "map-mod-chip-reflect_phys");
                        click(cx, "settings-preset-map-new");
                        click(cx, "settings-preset-map-chip-p1");
                        right_click(cx, "settings-preset-map-chip-p1");
                        click(cx, "settings-menu-rename");
                    },
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-menu-danger",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::MapInfo,
                            window,
                            cx,
                        )
                    },
                    |_, cx| right_click(cx, "map-mod-chip-reflect_phys"),
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-map-info-end",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            recall_settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::MapInfo,
                            window,
                            cx,
                        )
                    },
                    |_, cx| scroll_down(cx),
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-menu",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::Guide,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        right_click(cx, "character-slot-1");
                    },
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-font",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::General,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        click(cx, "settings-font-select");
                        let popup = cx.debug_bounds("settings-font-popup").unwrap();
                        let size = cx.update(|window, _| window.viewport_size());
                        assert!(popup.left() >= px(0.) && popup.right() <= size.width);
                        assert!(popup.top() >= px(0.) && popup.bottom() <= size.height);
                        assert!(cx.debug_bounds("settings-font-input").is_some());
                    },
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-finder",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::General,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        cx.simulate_keystrokes("ctrl-f");
                        cx.simulate_input("맵");
                        cx.simulate_keystrokes("down");
                        cx.run_until_parked_with_frame();
                        assert!(cx.debug_bounds("settings-finder-results").is_some());
                    },
                )
                .await;
            for (name, failed) in [
                ("settings-general-league", false),
                ("settings-general-league-error", true),
            ] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                SettingsSection::General,
                                window,
                                cx,
                            )
                        },
                        move |view, cx| {
                            scroll_down(cx);
                            click(cx, "settings-league_poe1");
                            let leagues = if failed {
                                Vec::new()
                            } else {
                                [
                                    ("Sample", "견본 리그"),
                                    ("Standard", "스탠다드"),
                                    ("Hardcore", "하드코어"),
                                ]
                                .map(|(name, display)| exile_core::rune_ninja::NinjaLeague {
                                    name: name.into(),
                                    display_name: display.into(),
                                })
                                .to_vec()
                            };
                            view.update(cx, |view, cx| view.set_price_leagues(leagues, failed, cx));
                            cx.run_until_parked_with_frame();
                            if failed {
                                cx.simulate_keystrokes("escape");
                                cx.run_until_parked_with_frame();
                                assert!(cx.debug_bounds("price-leagues-error").is_some());
                            } else {
                                assert!(cx.debug_bounds("price-leagues-popup").is_some());
                            }
                        },
                    )
                    .await;
            }
            for (name, gems) in [("settings-guide-general", false), ("settings-guide-gems", true)] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                SettingsSection::Guide,
                                window,
                                cx,
                            )
                        },
                        move |_, cx| {
                            assert!(cx.debug_bounds("character-open-gems").is_some());
                            if gems {
                                click(cx, "character-open-gems");
                                assert!(cx.debug_bounds("character-gems-modal").is_some());
                            } else {
                                click(cx, "settings-guide-tab-general");
                            }
                        },
                    )
                    .await;
            }
            let long_names_model = cx.new(|_| long_names_model);
            gallery
                .shot(
                    cx,
                    "settings-guide-long-names",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            long_names_model.clone(),
                            fonts.clone(),
                            SettingsSection::Guide,
                            window,
                            cx,
                        )
                    },
                )
                .await;
            let no_pob_model = cx.new(|_| no_pob_model);
            gallery
                .interactive_shot(
                    cx,
                    "settings-guide-character-no-pob",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            no_pob_model.clone(),
                            fonts.clone(),
                            SettingsSection::Guide,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        assert!(cx.debug_bounds("character-pob-card").is_none());
                        assert!(cx.debug_bounds("character-import-pob").is_some());
                    },
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-guide-character-reset",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::Guide,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        click(cx, "character-condition-league-start");
                        assert!(cx
                            .debug_bounds("character-conditions:적용하면 진행이 초기화됩니다.")
                            .is_some());
                        assert!(cx.debug_bounds("notice-icon:warning").is_some());
                        assert!(cx.debug_bounds("character-conditions-cancel").is_some());
                        assert!(cx.debug_bounds("character-conditions-apply").is_some());
                    },
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-guide-rename",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::Guide,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        right_click(cx, "character-slot-2");
                        click(cx, "settings-menu-rename");
                        assert!(cx.debug_bounds("character-rename").is_some());
                    },
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "settings-alarm-error",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::Alarm,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        click(cx, "qol-timer-time-input");
                        cx.simulate_input("내일");
                        click(cx, "qol-add-timer");
                        assert!(cx.debug_bounds("input-invalid").is_some());
                    },
                )
                .await;
            let tracked_model = cx.new(|_| tracked_model);
            for (name, listed) in [
                ("settings-guide-tracked-list", true),
                ("settings-guide-tracked-error", false),
            ] {
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                settings.clone(),
                                tracked_model.clone(),
                                fonts.clone(),
                                SettingsSection::Guide,
                                window,
                                cx,
                            )
                        },
                        move |_, cx| {
                            if listed {
                                click(cx, "character-tracked-list");
                                assert!(cx.debug_bounds("settings-menu").is_some());
                            } else {
                                click(cx, "character-tracked");
                                cx.simulate_keystrokes("ctrl-a backspace");
                                cx.simulate_input("견본둘");
                                cx.simulate_keystrokes("enter");
                                cx.run_until_parked_with_frame();
                                assert!(cx.debug_bounds("character-tracked-error").is_some());
                            }
                        },
                    )
                    .await;
            }
            gallery
                .interactive_shot(
                    cx,
                    "settings-hotkey-clear-focus",
                    settings_size,
                    |window, cx| {
                        SettingsWindow::new(
                            settings.clone(),
                            model.clone(),
                            fonts.clone(),
                            SettingsSection::Hotkeys,
                            window,
                            cx,
                        )
                    },
                    |_, cx| {
                        let clear = cx.debug_bounds("settings-guide_hint-clear").unwrap();
                        // 포커스 테두리를 제외하고, 단추 중앙에 ×가 그려졌는지 확인한다.
                        let has_cross = |cx: &mut VisualTestContext| {
                            cx.update(|window, cx| {
                                window.draw(cx).clear(cx);
                                let image = window.render_to_image().unwrap();
                                let center = clear.center();
                                let x = (f32::from(center.x) * window.scale_factor()) as u32;
                                let y = (f32::from(center.y) * window.scale_factor()) as u32;
                                let stride = image.size().width.0 as usize;
                                let pixels = image.pixels();
                                (y - 6..y + 6).any(|y| {
                                    let row = y as usize * stride;
                                    (x - 6..x + 6).any(|x| pixels[row + x as usize][2] > 120)
                                })
                            })
                        };
                        cx.simulate_keystrokes("tab tab tab tab");
                        assert!(!has_cross(cx), "키 행에 포커스가 있으면 ×는 숨긴다");
                        cx.simulate_keystrokes("tab");
                        assert!(has_cross(cx), "지우기 단추에 포커스가 있으면 ×를 보인다");
                    },
                )
                .await;
            for (name, key, press) in [
                (
                    "settings-hotkey-record",
                    SettingKey::GuideHint,
                    None,
                ),
                (
                    "settings-hotkey-record-conflict",
                    SettingKey::GuideNext,
                    Some("f3"),
                ),
                (
                    "settings-hotkey-record-unsupported",
                    SettingKey::GuideNext,
                    Some("menu"),
                ),
            ] {
                gallery
                    .prepared_shot(
                        cx,
                        name,
                        settings_size,
                        |window, cx| {
                            SettingsWindow::new(
                                settings.clone(),
                                model.clone(),
                                fonts.clone(),
                                SettingsSection::Hotkeys,
                                window,
                                cx,
                            )
                        },
                        move |view, window, cx| {
                            view.update(cx, |view, cx| view.record_hotkey(
                                    exile_core::settings::HotkeyTarget::Setting(key),
                                    window,
                                    cx,
                                ));
                            if let Some(press) = press {
                                window.draw(cx).clear(cx);
                                window.dispatch_event(
                                    PlatformInput::KeyDown(gpui::KeyDownEvent {
                                        keystroke: gpui::Keystroke {
                                            modifiers: gpui::Modifiers::default(),
                                            key: press.to_owned(),
                                            key_char: None,
                                        },
                                        is_held: false,
                                        prefer_character_input: false,
                                    }),
                                    cx,
                                );
                            }
                        },
                    )
                    .await;
            }
            let mut pick = LayoutPick::default();
            for (name, pick) in [("guide-layouts", pick.clone()), ("guide-layouts-picked", {
                pick.press(&layouts, 1);
                pick.press(&layouts, exile_core::layouts::ROTATE_KEY);
                pick
            })] {
                let request = LayoutRequest {
                    view: pick.view(&layouts),
                    files: layouts.clone(),
                };
                match GuideHintPictures::layouts(&request) {
                    Ok(pictures) => {
                        gallery
                            .shot(cx, name, (300, 921), |_, _| {
                                pictures.preview(0.5, 5., |_| {})
                            })
                            .await;
                    }
                    Err(error) => gallery.report(name, Err(error)),
                }
            }
            match GuideHintPictures::hint(&user_sheets.join("붙여넣기 01.png")) {
                Ok(picture) => {
                    gallery
                        .shot(cx, "guide-hint", (640, 300), |_, _| picture)
                        .await;
                }
                Err(error) => gallery.report("guide-hint", Err(error)),
            }
            gallery
                .shot(cx, "guide-panel", (440, 232), |_, cx| {
                    GuidePanel::new(model.clone(), cx)
                })
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "guide-panel-optional",
                    (440, 84),
                    |_, cx| {
                        let model = cx.new(|_| optional_model);
                        GuidePanel::new(model, cx)
                    },
                    |_, cx| {
                        assert!(cx.debug_bounds("guide-marker-0").is_some());
                        assert!(cx.debug_bounds("guide-line-1").is_none());
                    },
                )
                .await;
            for (name, xp_model) in xp_models {
                let xp_model = cx.new(|_| xp_model);
                gallery
                    .shot(cx, name, (440, 232), |_, cx| GuidePanel::new(xp_model, cx))
                    .await;
            }
            gallery
                .shot(cx, "guide-panel-timeline", (285, 202), |_, cx| {
                    let model = cx.new(|_| timeline_model);
                    GuidePanel::new(model, cx)
                })
                .await;
            let timer_model = cx.new(|_| timer_model);
            gallery
                .shot(cx, "guide-panel-timer", (440, 232), |_, cx| {
                    GuidePanel::new(timer_model, cx)
                })
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "pob-notes",
                    (440, 300),
                    |_, cx| {
                        let mut view = PobNotesView::new(model.clone(), cx);
                        view.set_limits(PhysicalSize { width: 440, height: 300 }, cx);
                        view
                    },
                    |view, cx| {
                        click(cx, "pob-notes-toggle");
                        assert!(cx.update(|_, cx| view.read(cx).expanded()));
                    },
                )
                .await;
            gallery
                .shot(
                    cx,
                    "guide-select",
                    guide_select::physical_size(FONT_SIZE, 2, false),
                    |_, cx| GuideSelect::new(model.clone(), cx),
                )
                .await;
            let paused_model = cx.new(|_| paused_model);
            gallery
                .shot(
                    cx,
                    "guide-select-paused",
                    guide_select::physical_size(FONT_SIZE, 2, true),
                    |_, cx| GuideSelect::new(paused_model.clone(), cx),
                )
                .await;
            gallery
                .shot(cx, "map-info", (520, 430), |_, _| {
                    MapInfoView::new(fixtures::map_report(), true)
                })
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "map-info-mock",
                    (400, 365),
                    |_, _| MapInfoView::new(fixtures::map_report(), true).with_thresholds(MapRollThresholds {
                        min_quantity: 60,
                        min_rarity: 20,
                        min_pack_size: 20,
                    }),
                    |_, cx| click(cx, "map-info-toggle-mods:모든 모드 (3)"),
                )
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "map-info-long-uncertain",
                    (400, 480),
                    |_, _| MapInfoView::new(fixtures::uncertain_map_report(), true),
                    |_, cx| {
                        let hint = cx.debug_bounds("map-info-rank-hint").unwrap();
                        let reset = cx.debug_bounds("hint:기본값").unwrap();
                        assert!(reset.right() <= hint.right(), "{reset:?} {hint:?}");
                    },
                )
                .await;
            gallery
                .shot(cx, "map-info-waystone", (520, 430), |_, _| {
                    MapInfoView::new(fixtures::waystone_report(), true)
                })
                .await;
            gallery
                .shot(cx, "map-tracker", (432, 440), |_, _| {
                    MapTrackerView::new(fixtures::map_tracker())
                })
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "map-tracker-50",
                    (432, 440),
                    |_, _| MapTrackerView::new(fixtures::full_map_tracker()),
                    |_, cx| {
                        // 실제 글꼴로 필터를 켜고 끌 때도 탭과 바닥줄이 제자리에 있어야 한다.
                        let targets = |cx: &mut VisualTestContext| {
                            ["map-tracker-tab-maps", "map-tracker-same-map", "map-tracker-actions"]
                                .map(|id| cx.debug_bounds(id).unwrap())
                        };
                        let before = targets(cx);
                        click(cx, "map-tracker-same-map");
                        assert!(cx.debug_bounds("map-tracker-all").is_some());
                        assert_eq!(targets(cx), before);
                        click(cx, "map-tracker-all");
                        assert_eq!(targets(cx), before);
                        let list = cx.debug_bounds("map-tracker-runs").unwrap();
                        cx.update(|window, cx| {
                            scroll_to_end(window, cx, list.center());
                            window.draw(cx).clear(cx);
                        });
                        let last = cx.debug_bounds("map-tracker-run-49").unwrap();
                        assert!(last.top() < list.bottom() && last.bottom() > list.top());
                    },
                )
                .await;
            gallery
                .shot(cx, "map-tracker-paused", (432, 440), |_, _| {
                    MapTrackerView::new(fixtures::map_tracker()).of_game(
                        exile_core::game::Game::Poe1,
                        Some(LOG_PAUSED),
                    )
                })
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "map-tracker-stats",
                    (432, 440),
                    |_, _| MapTrackerView::new(fixtures::map_tracker()),
                    |_, cx| {
                        click(cx, "map-tracker-tab-maps");
                        assert!(cx.debug_bounds("map-tracker-maps-header").is_some());
                    },
                )
                .await;
            let essence = || {
                exile_core::essence::poe1_table_for("Wailing Essence of Hatred")
                    .expect("증오 에센스 표")
            };
            gallery
                .shot(cx, "essence-table", (720, 200), move |_, _| {
                    EssenceTableView::new(essence())
                })
                .await;
            gallery
                .prepared_shot(
                    cx,
                    "essence-table-hover",
                    (720, 220),
                    move |_, _| EssenceTableView::new(essence()),
                    |view, _, cx| view.update(cx, |view, cx| view.hover(2, true, cx)),
                )
                .await;
            gallery
                .shot(cx, "essence-table-scroll", (720, 160), move |_, _| {
                    EssenceTableView::new(
                        exile_core::essence::poe1_table_for("Shrieking Essence of Zeal").unwrap(),
                    )
                    .with_max_size(PhysicalSize {
                        width: 240,
                        height: 150,
                    })
                })
                .await;
            let item_menu = ItemMenuWindow::new(vec![
                "아이템 위키".into(),
                "거래소 검색".into(),
                "빌드 참고".into(),
            ])
            .with_notes(vec!["몬스터 타락 시 특수 에센스로 변환 가능".into()]);
            // PoE2 화폐 설명처럼 창 폭보다 긴 글. 창 폭에 맞춰 여러 줄로 나뉘어야 한다.
            let long_note_menu = ItemMenuWindow::new(vec![
                "PoE2DB: 화폐".into(),
                "거래소 검색".into(),
            ])
            .with_notes(vec![
                "방어구 또는 허리띠에 붙은 속성을 선택하여 업그레이드 제련의 징표를 적용합니다. \
                 재련 작업대에서 해당 속성의 등급을 올릴 수 있게 됩니다."
                    .into(),
            ]);
            for (name, mut menu) in [
                ("item-menu", item_menu),
                ("item-menu-long-note", long_note_menu),
                ("item-info", item_info_menu()),
                ("item-gear-helmet", gear_menu(&[OLD_HELMET], NEW_HELMET)),
                ("item-gear-saved", gear_menu(&[OLD_HELMET], OLD_HELMET.0)),
                ("item-gear-rings", gear_menu(&[LEFT_RING, RIGHT_RING], NEW_RING)),
                ("item-gear-two-hander", gear_menu(&[OLD_AXE, OLD_SHIELD], NEW_AXE)),
                ("item-menu-fast-travel", fast_travel_menu()),
            ] {
                let size = cx.update(|cx| menu.physical_size(cx, 640));
                gallery.shot(cx, name, size, |_, _| menu).await;
            }
            let rows = search_rows();
            let size = (
                search_menu::menu_width(FONT_SIZE, 640),
                search_menu::window_height(&rows, FONT_SIZE),
            );
            gallery
                .shot(cx, "search-menu", size, |_, cx| {
                    let mut menu = SearchMenu::default();
                    menu.set_context(
                        search_menu::SearchContext {
                            title: "전체 목록".into(),
                            hotkey: Some("Ctrl+D".into()),
                            wheel_hint: true,
                        },
                        cx,
                    );
                    menu.set_rows(rows, cx);
                    menu
                })
                .await;
            gallery
                .shot(cx, "cheatsheets", (760, 540), |_, _| {
                    CheatSheetView::new(exile_core::game::Game::Poe1, SheetTab::Betrayal)
                })
                .await;
            gallery
                .shot(cx, "cheatsheets-search", (760, 540), |_, cx| {
                    let mut view = CheatSheetView::new(
                        exile_core::game::Game::Poe1,
                        SheetTab::VendorRecipes,
                    );
                    let id = view.start_typing(cx).unwrap();
                    for key in "ghkvP".chars() {
                        view.type_key(id, exile_platform::hook::TextKey::Char(key), cx);
                    }
                    view
                })
                .await;
            gallery
                .shot(cx, "cheatsheets-ranked", (760, 540), |_, _| {
                    use exile_core::cheatsheets::{RewardRank, RewardRanks};
                    CheatSheetView::new(exile_core::game::Game::Poe1, SheetTab::Betrayal)
                        .with_betrayal_ranks(Some(RewardRanks::from([
                            ("Gravicius/transportation".into(), RewardRank::First),
                            ("Tora/research".into(), RewardRank::First),
                            ("Tora/transportation".into(), RewardRank::Third),
                            ("Vorici/fortification".into(), RewardRank::Second),
                            ("Hillock/research".into(), RewardRank::Second),
                            ("Rin/transportation".into(), RewardRank::Third),
                            ("Vagan/research".into(), RewardRank::Second),
                        ])))
                })
                .await;
            gallery
                .shot(cx, "cheatsheets-image", (760, 540), |_, cx| {
                    let mut view =
                        CheatSheetView::new(exile_core::game::Game::Poe1, SheetTab::Betrayal)
                            .with_user_sheets(exile_app::ui::cheatsheets::scan_user_sheets(
                                &user_sheets,
                            ))
                            .with_user_dir(user_sheets.clone());
                    view.select_user_digit(0, cx);
                    view
                })
                .await;
            for (name, ranks) in [
                ("cheatsheets-paste-error", None),
                ("cheatsheets-ranked-paste-error", Some(Default::default())),
            ] {
                let user_sheets = user_sheets.clone();
                gallery
                    .shot(cx, name, (760, 540), move |_, cx| {
                        let mut view =
                            CheatSheetView::new(exile_core::game::Game::Poe1, SheetTab::Betrayal)
                                .with_betrayal_ranks(ranks)
                                .with_user_dir(user_sheets)
                                .with_clipboard(|| {
                                    Err("그림이 너무 큽니다(5120×2880). 4096×4096 이하로 캡처하세요".into())
                                });
                        view.paste(cx);
                        view
                    })
                    .await;
            }
            gallery
                .shot(cx, "anoints-stock-error", (588, 400), |_, _| {
                    use exile_core::{anoints::StockLoadStatus, game::Game};
                    let pack = exile_core::datapack::DataPack::load(
                        &Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("../core/tests/fixtures/datapack-mini"),
                        Game::Poe1,
                    )
                    .unwrap();
                    exile_app::ui::anoints::AnointsView::new(Game::Poe1, (Default::default(), exile_core::anoints::LoadStatus::Missing), vec![])
                        .with_inventory(
                            std::sync::Arc::new(pack),
                            "anoints_stock.json".into(),
                            StockLoadStatus::Corrupt {
                                backup_saved: true,
                                error: String::new(),
                            },
                        )
                })
                .await;
            gallery
                .shot(cx, "anoints", (588, 1080), |_, _| {
                    use exile_core::{anoints::AnointDatabase, game::Game};
                    let db = AnointDatabase::parse(Game::Poe1, r#"{
                      "amulets": [
                        {"name":"Acrimony","oils":[1,10,10],"stats":["지속 피해 배율 +15%"]},
                        {"name":"Tireless","oils":[11,11,11],"stats":["최대 생명력 10% 증가","소모 효율 10% 증가"]},
                        {"name":"Holy Fire","oils":[7,3,2],"stats":["지속 화염 피해 배율 +12%","화염 저항 +24%"]}
                      ],
                      "rings": [{"oils":[1,3],"stats":["화염구 탑의 피해 25% 증가"]}]
                    }"#).unwrap();
                    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../core/tests/fixtures/datapack-mini");
                    let mut pack =
                        exile_core::datapack::DataPack::load(&fixtures, Game::Poe1).unwrap();
                    for (en, ko) in [
                        ("Acrimony", "신랄"),
                        ("Tireless", "끈기"),
                        ("Holy Fire", "신성한 불꽃"),
                    ] {
                        pack.passive_names.insert(en.into(), ko.into());
                    }
                    exile_app::ui::anoints::AnointsView::new(Game::Poe1, (std::sync::Arc::new(db), exile_core::anoints::LoadStatus::Loaded(4)), vec![9, 4])
                        .with_inventory(
                            std::sync::Arc::new(pack),
                            std::path::PathBuf::from("anoints_stock.json"),
                            exile_core::anoints::StockLoadStatus::Missing,
                        )
                })
                .await;
            gallery
                .shot(cx, "anoints-stock", (616, 62), |_, cx| {
                    use exile_app::ui::anoints::{AnointsView, StockStrip};
                    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../core/tests/fixtures/datapack-mini");
                    let pack = exile_core::datapack::DataPack::load(
                        &fixtures,
                        exile_core::game::Game::Poe1,
                    )
                    .unwrap();
                    let anoints = cx.new(|_| {
                        AnointsView::new(
                            exile_core::game::Game::Poe1,
                            (Default::default(), exile_core::anoints::LoadStatus::Missing),
                            vec![9, 4, 6, 2, 0, 3],
                        )
                        .with_inventory(
                            std::sync::Arc::new(pack),
                            std::path::PathBuf::from("anoints_stock.json"),
                            exile_core::anoints::StockLoadStatus::Missing,
                        )
                    });
                    StockStrip::new(anoints, cx)
                })
                .await;
            gallery
                .shot(cx, "notepad-pinned", (300, 76), |_, cx| {
                    use exile_app::ui::notepad::{PinnedNotepadView, QolModel};
                    let model = cx.new(|_| {
                        let mut model = QolModel::default();
                        model.notes.rename_tab("다음 목표");
                        model.notes.set_body("저항 확인\n보상 젬 받기");
                        model.notes.toggle_pin(model.notes.active_tab);
                        model
                    });
                    PinnedNotepadView::new(model, cx)
                })
                .await;
            for (name, keys) in [
                ("quick-note-empty", ""),
                ("quick-note-stopped", "vhxkf 2ro skadma"),
                ("quick-note-typing", "vhxkf 2ro skadma"),
                (
                    "quick-note-long",
                    "vhxkf 2ro skadma, ckdrhdptj 3qjsWo xoq ghkrdlsgkrh wleh 5wkd rkwudhrl, anfdir codnrl Rmxqkr",
                ),
            ] {
                gallery
                    .shot(cx, name, (460, 40), |_, cx| {
                        use exile_app::ui::notepad::{QolModel, QuickNoteView};
                        let model = cx.new(|_| {
                            let mut model = QolModel::default();
                            model.toggle_quick_draft();
                            let id = model.quick_draft_id().expect("열린 입력칸");
                            for key in keys.chars() {
                                model.type_quick_note(id, exile_platform::hook::TextKey::Char(key));
                            }
                            if name == "quick-note-stopped" {
                                model.stop_quick_draft();
                            }
                            model
                        });
                        QuickNoteView::new(model, cx)
                    })
                    .await;
            }
            gallery
                .shot(cx, "alarm", (420, 360), |_, cx| {
                    use exile_app::ui::notepad::{AlarmView, QolModel};
                    let model = cx.new(|_| {
                        use exile_core::notepad::AlarmKind;
                        let mut model = QolModel::default();
                        let now = std::time::Instant::now();
                        let ago = now - std::time::Duration::from_secs(72);
                        let countdown = |total_secs, repeat| AlarmKind::Countdown { total_secs, repeat };
                        model.clock.start(ago, countdown(60, false), Some("플라스크".into()));
                        model.clock.start(now, countdown(300, false), None);
                        let buff = model.clock.start(ago, countdown(90, true), Some("버프".into()));
                        model.clock.toggle_pause(buff.unwrap(), now);
                        model.clock.start(ago, AlarmKind::Stopwatch, None);
                        model.clock.expired(now);
                        model
                    });
                    AlarmView::new(model, cx)
                })
                .await;
            gallery
                .shot(cx, "alarm-empty", (420, 360), |_, cx| {
                    use exile_app::ui::notepad::{AlarmView, QolModel};
                    let model = cx.new(|_| QolModel::default());
                    AlarmView::new(model, cx)
                })
                .await;
            for (name, height, many) in
                [("gem-links", 420, true), ("gem-links-compact", 300, false)]
            {
                gallery
                    .shot(cx, name, (400, height), |_, _| {
                        use exile_core::{
                            datapack::DataPack,
                            game::Game,
                            gem_links::{LinkTarget, links_for},
                            ids::GemId,
                            pob::xml::parse_xml,
                        };
                        let pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1)
                            .expect("datapack-mini fixture");
                        let xml = std::fs::read(fixtures.join("pob/fixed_build.xml"))
                            .expect("fixed_build.xml PoB fixture");
                        let pob = parse_xml(&xml, &pack).expect("parse PoB fixture");
                        let target = LinkTarget::Cut(GemId::from(
                            "Metadata/Items/Gems/SupportGemArcaneSurge",
                        ));
                        let mut sets = links_for(&pob, &target, &pack);
                        if !many {
                            sets.retain(|set| set.set_index == 5);
                        }
                        let selected = sets
                            .iter()
                            .position(|set| set.set_index == 5)
                            .expect("Early Game 세트");
                        GemLinksView::new(&pack, &target, sets)
                            .with_width(400)
                            .with_selected(selected)
                            .with_level(Some(16))
                    })
                    .await;
            }
            for (name, filtered) in [("gem-cut", false), ("gem-cut-filtered", true)] {
                gallery
                    .shot(cx, name, (360, 440), |_, _| {
                        use exile_core::{
                            datapack::{DataPack, GemKind},
                            game::Game,
                            pob::xml::parse_xml,
                            state::SlotState,
                        };
                        let pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1)
                            .expect("datapack-mini fixture");
                        let xml = std::fs::read(fixtures.join("pob/fixed_build.xml"))
                            .expect("fixed_build.xml PoB fixture");
                        let pob = parse_xml(&xml, &pack).expect("parse PoB fixture");
                        // 가진 젬만 남기면 필터가 모두 숨긴다.
                        let acquired = pob
                            .skill_sets
                            .iter()
                            .flat_map(|set| &set.groups)
                            .flat_map(|group| &group.gems)
                            .filter_map(|gem| gem.gem.clone())
                            .filter(|_| filtered)
                            .collect();
                        let state = SlotState {
                            skill_set_selection: vec![true; pob.skill_sets.len()],
                            gem_cut_only_eligible: filtered,
                            acquired,
                            ..SlotState::default()
                        };
                        GemCutView::new(&pob, &state, (state.last_level, &state.acquired), GemKind::Support, &pack, None, |_, _| {})
                            .expect("젬 세공 패턴")
                    })
                    .await;
            }
            if gallery.select("acquire-popup") {
                let purchase = cx.update(|cx| fixtures::purchase(model.read(cx)));
                let captured = match purchase {
                    Ok(purchase) => {
                        gallery
                            .capture(
                                cx,
                                "acquire-popup",
                                (240, 96),
                                |_, cx| {
                                    AcquireView::new(
                                        model.clone(),
                                        purchase,
                                        240,
                                        Rc::default(),
                                        Rc::new(|_, _| {}),
                                        cx,
                                    )
                                },
                                |_, _| {},
                            )
                            .await
                    }
                    Err(error) => Err(error),
                };
                gallery.report("acquire-popup", captured);
            }
            gallery
                .shot(cx, "calibrate", (640, 360), fixtures::calibrate)
                .await;
            for (name, id, title) in [
                ("calibrate-passive-tree", "passive_tree", "패시브 트리"),
                ("calibrate-runeshaping", "builtin:runeshaping", "룬형성"),
            ] {
                gallery
                    .shot(cx, name, (1280, 720), |_, cx| {
                        fixtures::calibrate_view((1280, 720), id, title, cx)
                    })
                    .await;
            }
            gallery
                .shot(cx, "debug-panel", (610, 352), |_, cx| {
                    DebugPanel::new(model.clone(), cx)
                })
                .await;
            gallery
                .shot(cx, "toast", (432, 72), |_, _| {
                    let notice = UiNotice::new(
                        "sample",
                        "견본 가이드를 불러왔습니다",
                        NoticeLevel::Info,
                    )
                    .with_detail("1막 | 현재 해안지대");
                    let id = NoticeQueue::default().push(notice.clone(), None);
                    NoticeView::new(id, &notice, None, (432, 72), Rc::default())
                })
                .await;
            gallery
                .shot(cx, "toast-first-connect", (432, 72), |_, _| {
                    let notice = UiNotice::new(
                        "first-connect",
                        "PoE2에 연결했습니다",
                        NoticeLevel::Success,
                    )
                    .with_detail("ESC를 길게 누르면 퀵메뉴가 열립니다")
                    .with_detail_key("ESC")
                    .at_top_center();
                    let id = NoticeQueue::default().push(notice.clone(), None);
                    NoticeView::new(id, &notice, None, (432, 72), Rc::default())
                })
                .await;
            gallery
                .shot(cx, "toast-pob-level", (432, 76), |_, _| {
                    let notice = UiNotice::new(
                        "pob-level",
                        "Lv.12: PoB 전환",
                        NoticeLevel::Info,
                    )
                    .with_detail("트리\u{a0}「12-30\u{a0}클리어\u{a0}속도」 | 스킬\u{a0}세트\u{a0}「Level\u{a0}12」 | 묶음\u{a0}「Lvl\u{a0}12\u{a0}Arc」 | 노트\u{a0}「Level\u{a0}12」");
                    let id = NoticeQueue::default().push(notice.clone(), None);
                    NoticeView::new(id, &notice, None, (432, 76), Rc::default())
                })
                .await;
            gallery
                .shot(cx, "toast-campaign-split", (432, 76), |_, _| {
                    let notice = UiNotice::new(
                        "campaign-split",
                        "3막 완료 | 1:12:40",
                        NoticeLevel::Info,
                    )
                    .with_detail("최고 기록 대비 −2:05 | 최고 1:14:45");
                    let id = NoticeQueue::default().push(notice.clone(), None);
                    NoticeView::new(id, &notice, None, (432, 76), Rc::default())
                })
                .await;
            gallery
                .shot(cx, "toast-map-event", (432, 64), |_, _| {
                    let notice = UiNotice::new(
                        "map-event-hideout-3",
                        "맵에 은신처 발견 (3등급)",
                        NoticeLevel::Warning,
                    )
                    .banner(5);
                    let id = NoticeQueue::default().push(notice.clone(), None);
                    NoticeView::new(id, &notice, None, (432, 64), Rc::default())
                })
                .await;
            gallery
                .shot(cx, "toast-plain", (432, 56), |_, _| {
                    let notice = UiNotice::new(
                        "sample-plain",
                        "지도 요약을 복사했습니다",
                        NoticeLevel::Success,
                    );
                    let id = NoticeQueue::default().push(notice.clone(), None);
                    NoticeView::new(id, &notice, None, (432, 56), Rc::default())
                })
                .await;
            gallery
                .interactive_shot(
                    cx,
                    "toast-long",
                    (432, 96),
                    |_, _| {
                        let notice = UiNotice::new(
                            "sample-long",
                            "가이드에 필요한 지역 정보가 데이터 팩에 없습니다. 최신 데이터 팩을 설치한 뒤 가이드를 다시 불러오세요.",
                            NoticeLevel::Warning,
                        );
                        let id = NoticeQueue::default().push(notice.clone(), None);
                        NoticeView::new(id, &notice, None, (432, 96), Rc::default())
                    },
                    |_, cx| {
                        let text = cx.debug_bounds("notice-text").unwrap();
                        assert!(text.size.height > px(24.) && text.bottom() <= px(96.));
                    },
                )
                .await;
            for (name, hover) in [("toast-search-empty", false), ("toast-search-hover", true)] {
                let clicked = Rc::new(Cell::new(None));
                let choice = clicked.clone();
                gallery
                    .interactive_shot(
                        cx,
                        name,
                        (432, 96),
                        |_, _| {
                            let mut notice = UiNotice::new(
                                "search-empty",
                                "상인에 항목이 없습니다",
                                NoticeLevel::Info,
                            );
                            notice.actions = vec![NoticeAction::OpenRegexSettings];
                            let id = NoticeQueue::default().push(notice.clone(), None);
                            NoticeView::new(
                                id,
                                &notice,
                                Some(Rc::new(move |event| choice.set(Some(event.action())))),
                                (432, 96),
                                Rc::default(),
                            )
                        },
                        |_, cx| {
                            if hover {
                                let button = "notice-button:설정에서 추가";
                                click(cx, button);
                                assert_eq!(clicked.get(), Some(NoticeAction::OpenRegexSettings));
                                let position = cx.debug_bounds(button).unwrap().center();
                                cx.update(|window, cx| {
                                    window.dispatch_event(
                                        PlatformInput::MouseMove(MouseMoveEvent {
                                            position,
                                            ..Default::default()
                                        }),
                                        cx,
                                    );
                                });
                            }
                        },
                    )
                    .await;
            }
            gallery
                .shot(cx, "toast-warning", (432, 56), |_, _| {
                    let notice = UiNotice::new(
                        "map-event-hideout-3",
                        "은신처 (3등급)",
                        NoticeLevel::Warning,
                    );
                    let id = NoticeQueue::default().push(notice.clone(), None);
                    NoticeView::new(id, &notice, None, (432, 56), Rc::default())
                })
                .await;
            gallery
                .shot(cx, "toast-error", (432, 120), |_, _| {
                    let mut notice = UiNotice::new(
                        "guide-reset",
                        "2막 가이드를 되돌리지 못했습니다",
                        NoticeLevel::Error,
                    )
                    .with_detail("원인을 고친 뒤 다시 누르면 남은 사본만 되돌립니다");
                    notice.actions = vec![
                        NoticeAction::ResetBrokenGuide,
                        NoticeAction::DismissGuideError,
                    ];
                    let id = NoticeQueue::default().push(notice.clone(), None);
                    NoticeView::new(
                        id,
                        &notice,
                        Some(Rc::new(|_| {})),
                        (432, 120),
                        Rc::default(),
                    )
                })
                .await;
            for (name, state) in [
                (
                    "startup-download",
                    StartupState::Working {
                        text: exile_app::download::progress_text(6 << 20, 29 << 19),
                        progress: Some(0.41),
                        can_cancel: true,
                    },
                ),
                (
                    "startup-download-locked",
                    StartupState::Working {
                        text: "데이터 팩 설치 중".into(),
                        progress: None,
                        can_cancel: false,
                    },
                ),
                (
                    "startup-failed",
                    StartupState::Failed {
                        message: "PoE1 데이터 팩을 설치하지 못했습니다. ‘설정 폴더 열기’로 연 폴더의 쓰기 권한과 백신 차단을 확인하거나 설정 폴더의 settings.toml에서 datapack_dir 값에 받은 팩 폴더의 경로를 적으세요".into(),
                        needs_newer_app: false,
                    },
                ),
                (
                    "startup-newer",
                    StartupState::Failed {
                        message: "앱을 최신 버전으로 업데이트하세요".into(),
                        needs_newer_app: true,
                    },
                ),
            ] {
                let size = StartupWindow::physical_size(FONT_SIZE);
                gallery
                    .shot(cx, name, (size.width, size.height), |_, _| {
                        StartupWindow::new(exile_core::game::Game::Poe1, state, async_channel::unbounded().0)
                    })
                    .await;
            }
            let (compass, tracker) = lab_compass();
            let (width, height) = exile_core::lab::layout_size(1920);
            gallery
                .shot(cx, "lab", (width, height), |_, _| {
                    exile_app::ui::gallery::lab(
                        lab_picture(&compass, width, height),
                        &compass,
                        &tracker,
                        "견본 방 나",
                        2,
                        width,
                    )
                })
                .await;
            let (size, card) = exile_app::ui::gallery::lab_empty(FONT_SIZE);
            gallery.shot(cx, "lab-empty", size, |_, _| card).await;
            for (name, size, banner) in exile_app::ui::gallery::lab_import(FONT_SIZE) {
                gallery.shot(cx, name, size, |_, _| banner).await;
            }
            let (size, badges) = exile_app::ui::gallery::rune_ninja(reward_rows(), 1080);
            gallery.shot(cx, "rune-ninja", size, |_, _| badges).await;
            gallery
                .shot(cx, "rune-ninja-debug", (670, 680), |_, _| {
                    let rows = reward_rows();
                    let images = rows
                        .iter()
                        .map(|_| {
                            image::RgbaImage::from_pixel(560, 56, image::Rgba([38, 32, 28, 255]))
                        })
                        .collect();
                    exile_app::ui::gallery::rune_ninja_debug(images, rows)
                })
                .await;
            gallery
                .shot(cx, "stash-ninja", (900, 1080), |_, _| {
                    exile_app::ui::gallery::stash_ninja(stash_frame())
                })
                .await;
            for name in std::mem::take(&mut gallery.only) {
                gallery.report(&name, Err(anyhow!("unknown screenshot name")));
            }
            finished.set(Some(gallery.failed));
            cx.update(|cx| cx.quit());
        })
        .detach();
    };
    run_headless(start, &result)?;
    let failed = result
        .take()
        .context("GPUI exited before capture completed")?;
    ensure!(failed == 0, "{failed} UI screenshot(s) failed");
    Ok(())
}

fn layout_fixture(home: &Path) -> Result<Vec<ZoneFile>> {
    let dir = home.join("layouts");
    std::fs::create_dir_all(&dir)?;
    let line = |picture: &mut image::RgbImage, from: (f32, f32), to: (f32, f32), color| {
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1.) as u32;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, y) = (x as u32 + dx, y as u32 + dy);
                if x < 600 && y < 600 {
                    picture.put_pixel(x, y, color);
                }
            }
        }
    };
    let white = image::Rgb([230, 230, 230]);
    let green = image::Rgb([80, 220, 80]);
    let draw = |name: &str, clue: u32, full: bool, extra: bool| -> Result<()> {
        let mut picture = image::RgbImage::new(600, 600);
        let turn = clue as f32 * 0.9;
        let at = |radius: f32, angle: f32| {
            (
                300. + radius * (angle + turn).cos(),
                300. + radius * (angle + turn).sin(),
            )
        };
        if extra {
            for (from, to) in [((150., 300.), (450., 300.)), ((300., 150.), (300., 450.))] {
                line(&mut picture, from, to, green);
            }
        } else {
            let points: Vec<_> = (0..=8)
                .map(|i| at(if i % 2 == 0 { 220. } else { 120. }, i as f32 * 0.55))
                .collect();
            for pair in points.windows(2) {
                line(&mut picture, pair[0], pair[1], white);
            }
            if full {
                let rest: Vec<_> = (8..=13)
                    .map(|i| at(if i % 2 == 0 { 230. } else { 150. }, i as f32 * 0.55))
                    .collect();
                for pair in rest.windows(2) {
                    line(&mut picture, pair[0], pair[1], white);
                }
                line(&mut picture, points[2], rest[3], green);
            }
            let (x, y) = points[0];
            for dx in 0..24 {
                for dy in 0..24 {
                    let (px, py) = ((x as u32 + dx).min(599), (y as u32 + dy).min(599));
                    picture.put_pixel(px, py, image::Rgb([90, 40, 110]));
                }
            }
        }
        picture.save(dir.join(format!("g9_1 {name}.jpg")))?;
        Ok(())
    };
    for clue in 1..=4 {
        draw(&clue.to_string(), clue, false, false)?;
        draw(&format!("{clue}_1"), clue, true, false)?;
    }
    draw("x", 0, false, true)?;
    Ok(zone_files(&dir, "g9_1"))
}

/// 게임 그림 대신 쓰는 빠른 이동 핀. 가운데 칸 무늬로 목적지를 구별한다.
fn draw_travel_icons(pack: &Path) -> Result<()> {
    use exile_core::chat_macros::{FAST_TRAVEL_DESTINATIONS, fast_travel_icon_path};

    for (index, destination) in FAST_TRAVEL_DESTINATIONS.into_iter().enumerate() {
        let picture = image::RgbaImage::from_fn(56, 56, |x, y| {
            let (dx, dy) = (x as f32 - 27.5, y as f32 - 27.5);
            let cell = (x / 8 + y / 8 * 3) as usize % 7;
            image::Rgba(match dx.hypot(dy) {
                r if r > 27. => [0, 0, 0, 0],
                r if r > 23. => [200, 176, 120, 255],
                r if r < 16. && cell <= index => [220, 224, 230, 255],
                _ => [44, 52, 66, 255],
            })
        });
        let path = pack.join(fast_travel_icon_path(destination));
        std::fs::create_dir_all(path.parent().unwrap())?;
        picture.save(path)?;
    }
    Ok(())
}

#[cfg(not(windows))]
const LINUX_FONT_FAMILY: &str = "Noto Sans CJK KR";

fn run_headless(
    start: impl FnOnce(&mut App, TestAppContext),
    finished: &Cell<Option<usize>>,
) -> Result<()> {
    #[cfg(not(windows))]
    let text_system =
        std::sync::Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new(LINUX_FONT_FAMILY));
    #[cfg(windows)]
    let platform = gpui_platform::current_platform(false);
    #[cfg(windows)]
    let text_system = platform.text_system();
    #[cfg(windows)]
    futures::executor::block_on(platform.request_windowing(gpui::WindowingRequest::Windowed(
        gpui::GraphicalEnvironment::detect(),
    )))?;
    #[cfg(windows)]
    let renderer = move || WindowsShotRenderer::create(&*platform);
    #[cfg(not(windows))]
    let renderer = gpui_platform::current_headless_renderer;

    let cx = TestAppContext::builder()
        .with_text_system(text_system)
        .with_renderer_factory(renderer)
        .build();
    let bounds_context = cx.clone();
    cx.update(|cx| start(cx, bounds_context));
    for _ in 0..100_000 {
        cx.run_until_parked();
        if finished.get().is_some() {
            return Ok(());
        }
        cx.advance_clock(Duration::from_millis(16));
        std::thread::sleep(Duration::from_millis(1));
    }
    bail!("UI screenshots did not finish");
}

struct Gallery {
    out: PathBuf,
    bounds_context: TestAppContext,
    filtering: bool,
    only: BTreeSet<String>,
    failed: usize,
}

impl Gallery {
    fn select(&mut self, name: &str) -> bool {
        !self.filtering || self.only.remove(name)
    }

    fn report(&mut self, name: &str, result: Result<PathBuf>) {
        match result {
            Ok(path) => println!("{}", path.display()),
            Err(error) => {
                self.failed += 1;
                eprintln!("{name}: {error:#}");
            }
        }
    }

    async fn shot<V: Render + 'static>(
        &mut self,
        cx: &mut AsyncApp,
        name: &str,
        size: (u32, u32),
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) {
        self.prepared_shot(cx, name, size, build, |_, _, _| {})
            .await;
    }

    async fn prepared_shot<V: Render + 'static>(
        &mut self,
        cx: &mut AsyncApp,
        name: &str,
        size: (u32, u32),
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
        prepare: impl FnOnce(&Entity<V>, &mut Window, &mut App),
    ) {
        if self.select(name) {
            let result = self
                .capture(cx, name, size, build, |view, cx| {
                    cx.update(|window, cx| prepare(view, window, cx));
                })
                .await;
            self.report(name, result);
        }
    }

    async fn interactive_shot<V: Render + 'static>(
        &mut self,
        cx: &mut AsyncApp,
        name: &str,
        size: (u32, u32),
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
        prepare: impl FnOnce(&Entity<V>, &mut VisualTestContext),
    ) {
        if self.select(name) {
            let result = self.capture(cx, name, size, build, prepare).await;
            self.report(name, result);
        }
    }

    async fn capture<V: Render + 'static>(
        &self,
        cx: &mut AsyncApp,
        name: &str,
        (width, height): (u32, u32),
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
        prepare: impl FnOnce(&Entity<V>, &mut VisualTestContext),
    ) -> Result<PathBuf> {
        let window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds {
            origin: point(px(0.), px(0.)),
            size: gpui::size(px(width as f32), px(height as f32)),
        }));
        let window = self.bounds_context.application_handle().open_window(
            WindowOptions {
                kind: WindowKind::PopUp,
                show: false,
                focus: false,
                is_resizable: false,
                is_movable: false,
                is_minimizable: false,
                titlebar: None,
                window_background: WindowBackgroundAppearance::Transparent,
                window_bounds,
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(|cx| build(window, cx));
                cx.new(|cx| OverlayRoot::new(WindowTheme::Global, view, cx))
            },
        )?;
        let mut visual = VisualTestContext::from_window(window.into(), &self.bounds_context);
        visual.simulate_scale_factor_change(1.0);
        let captured = async {
            cx.background_executor()
                .timer(Duration::from_millis(64))
                .await;
            let view = cx.update_window(window.into(), |root, window, cx| {
                window.draw(cx).clear(cx);
                root.downcast::<OverlayRoot<V>>()
                    .map(|root| root.read(cx).view().clone())
                    .map_err(|_| anyhow!("unexpected root view"))
            })??;
            prepare(&view, &mut visual);
            cx.update_window(window.into(), |_, window, cx| {
                // A requested scroll lands in the next layout, so lay out once more.
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                window.render_to_image()
            })?
        }
        .await;
        cx.update_window(window.into(), |_, window, _| window.remove_window())?;
        let image = captured?;
        ensure!(
            image.size().width.0 as u32 == width && image.size().height.0 as u32 == height,
            "expected {width}×{height} client pixels, got {}×{}",
            image.size().width.0,
            image.size().height.0
        );
        let image = image::RgbaImage::from_raw_bgra(width, height, image.into_bytes())
            .context("invalid GPUI screenshot buffer")?;
        ensure!(
            image
                .pixels()
                .any(|pixel| pixel[3] != 0 && *pixel != image[(0, 0)]),
            "rendered image is blank"
        );
        if name.starts_with("startup-") {
            // WindowsShotRenderer는 투명한 창을, Linux의 WgpuHeadlessRenderer는 검은 바탕을 쓴다.
            // https://github.com/zed-industries/gpui/blob/dae5f99965b8da7f845223060411f6ad9058de72/crates/gpui_renderer_wgpu/src/wgpu_renderer.rs#L2838
            let clear = if cfg!(windows) {
                image::Rgba([0; 4])
            } else {
                image::Rgba([0, 0, 0, 255])
            };
            check_startup_pixels(&image, clear)?;
        }
        let path = self.out.join(format!("{name}.png"));
        let output = path.clone();
        cx.background_executor()
            .spawn(async move {
                image
                    .save(&output)
                    .with_context(|| format!("save {}", output.display()))
            })
            .await?;
        Ok(path)
    }
}

fn check_startup_pixels(image: &image::RgbaImage, clear: image::Rgba<u8>) -> Result<()> {
    let (width, height) = image.dimensions();
    let corners = [
        (0, 0),
        (width - 1, 0),
        (0, height - 1),
        (width - 1, height - 1),
    ];
    for point in corners {
        let pixel = image[point];
        ensure!(
            pixel == clear,
            "시작 창 모서리 {point:?}의 색이 {pixel:?}입니다. 기대한 바탕색은 {clear:?}입니다"
        );
    }
    let center = image[(width / 2, height / 2)];
    ensure!(
        center[3] == 255 && center != clear,
        "시작 창 가운데가 불투명한 패널 색이어야 합니다. 실제 색은 {center:?}입니다"
    );
    Ok(())
}

#[test]
fn startup_panel_leaves_the_renderers_clear_color_outside_its_corners() {
    let panel = image::Rgba([8, 9, 11, 255]);
    for clear in [image::Rgba([0; 4]), image::Rgba([0, 0, 0, 255])] {
        let mut shot = image::RgbaImage::from_pixel(5, 3, clear);
        shot[(2, 1)] = panel;
        check_startup_pixels(&shot, clear).unwrap();
        for point in [(0, 0), (4, 0), (0, 2), (4, 2)] {
            shot[point] = panel;
            assert!(check_startup_pixels(&shot, clear).is_err());
            shot[point] = clear;
        }
        shot[(2, 1)] = clear;
        assert!(check_startup_pixels(&shot, clear).is_err());
        shot[(2, 1)] = image::Rgba([8, 9, 11, 128]);
        assert!(check_startup_pixels(&shot, clear).is_err());
    }
}

#[cfg(windows)]
struct WindowsShotRenderer(Box<dyn gpui::PlatformWindow>);

#[cfg(windows)]
impl WindowsShotRenderer {
    fn create(
        platform: &dyn gpui::Platform,
    ) -> Result<Option<Box<dyn gpui::PlatformHeadlessRenderer>>> {
        // Use a hidden DirectX window as the renderer for the same scene whose
        // layout and selectors the headless GPUI window exposes.
        let handle = gpui::WindowHandle::<gpui::Empty>::new(gpui::WindowId::from(0));
        let window = platform.open_window(
            handle.into(),
            gpui::WindowParams {
                window_bounds: gpui::WindowBounds::Windowed(gpui::Bounds {
                    origin: point(px(0.), px(0.)),
                    size: gpui::size(px(1.), px(1.)),
                }),
                kind: WindowKind::PopUp,
                titlebar: None,
                is_movable: false,
                app_owns_titlebar_drag: false,
                is_resizable: false,
                is_minimizable: false,
                focus: false,
                show: false,
                icon: None,
                display_id: None,
                app_id: None,
                window_min_size: None,
            },
        )?;
        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        Ok(Some(Box::new(Self(window))))
    }
}

#[cfg(windows)]
impl gpui::PlatformHeadlessRenderer for WindowsShotRenderer {
    fn render_scene_to_image(
        &mut self,
        scene: &gpui::Scene,
        size: gpui::Size<gpui::DevicePixels>,
    ) -> Result<gpui::BgraImage> {
        use exile_platform::{Hwnd, window as native_window};
        use raw_window_handle::RawWindowHandle;

        let RawWindowHandle::Win32(handle) = self.0.window_handle()?.as_raw() else {
            bail!("expected a Win32 window");
        };
        let hwnd = Hwnd(handle.hwnd.get());
        for _ in 0..2 {
            let outer = native_window::outer_rect(hwnd).context("measure hidden native window")?;
            let (frame_w, frame_h) = native_window::settings_frame(hwnd, outer)?;
            let target = exile_core::geometry::PhysicalRect {
                width: u32::try_from(size.width.0)? + frame_w,
                height: u32::try_from(size.height.0)? + frame_h,
                ..outer
            };
            if outer == target {
                break;
            }
            native_window::place_now(hwnd, target)?;
        }
        let image = self.0.render_to_image(scene)?;
        let (width, height) = (u32::try_from(size.width.0)?, u32::try_from(size.height.0)?);
        let surface = image.size();
        ensure!(
            surface.width >= size.width && surface.height >= size.height,
            "DirectX surface is smaller than the GPUI viewport"
        );
        if surface == size {
            return Ok(image);
        }
        // Windows can clamp the backing window to a minimum size.
        let stride = surface.width.0 as usize * 4;
        let row = width as usize * 4;
        let mut pixels = image.into_bytes();
        if stride != row {
            for y in 1..height as usize {
                pixels.copy_within(y * stride..y * stride + row, y * row);
            }
        }
        pixels.truncate(row * height as usize);
        gpui::BgraImage::from_bgra(width, height, pixels)
    }

    fn render_scene(&mut self, _: &gpui::Scene, _: gpui::Size<gpui::DevicePixels>) -> Result<()> {
        Ok(())
    }

    fn sprite_atlas(&self) -> Rc<dyn gpui::PlatformAtlas> {
        self.0.sprite_atlas()
    }
}

fn item_info_menu() -> ItemMenuWindow {
    use exile_core::{datapack::DataPack, game::Game, item_info};

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = DataPack::load(&fixtures, Game::Poe1).unwrap();
    let clip =
        "도끼\n--------\n물리 피해: 80-160\n원소 피해: 30-60\n초당 공격 횟수: 1.50\n--------\n";
    let stats = item_info::parse(clip, &pack).unwrap();
    ItemMenuWindow::new(vec![
        "위키(영문): 한손 도끼".into(),
        "PoEDB: 속성 부여".into(),
        "Craft of Exile".into(),
    ])
    .with_stats(item_info::lines(&stats, Some(84)))
    .with_notes(vec!["성유 조합: 노랑 + 청록 + 검정".into()])
    .with_mods(mod_rows(&exile_core::item_info::mods(
        "{ 고정 속성 부여 }\n탄약 장전 또는 발사 불가\n--------\n\
{ 접두어 속성 부여 \"무거운\" (등급: 8) — 피해, 물리, 공격 }\n물리 피해 43(40-49)% 증가\n\
{ 훼손된 접두어 속성 부여 \"아마나무의\" (등급: 1) }\n유탄 스킬의 재사용 횟수 +1회\n\
{ 접미어 속성 부여 \"- 재빠름\" (등급: 3) }\n유탄 스킬의 재사용 대기시간 회복 속도 25(22-26)% 증가\n\
{ 접미어 속성 부여 \"- 활력\" (등급: 2) }\n최대 생명력 +80(70-89)\n\
{ 제작된 접미어 속성 부여 \"- 에센스\" (등급: 1) — 공격 }\n모든 공격 스킬 레벨 +3",
        false,
    )))
}

const OLD_HELMET: (&str, usize) = (
    "투구\n아이템 희귀도: 희귀\n공포 이마\n견본 투구\n--------\n방어도: 365\n--------\n아이템 레벨: 72\n--------\n\
{ 접두어 속성 부여 \"견본\" (등급: 6) }\n생명력 최대치 +55\n\
{ 접미어 속성 부여 \"견본\" (등급: 4) }\n화염 저항 +30%\n\
{ 접미어 속성 부여 \"견본\" (등급: 5) }\n지능 +24",
    0,
);
const NEW_HELMET: &str = "투구\n아이템 희귀도: 희귀\n심판 왕관\n견본 투구\n--------\n방어도: 412\n--------\n아이템 레벨: 78\n--------\n\
{ 접두어 속성 부여 \"견본\" (등급: 4) }\n생명력 최대치 +80\n\
{ 접미어 속성 부여 \"견본\" (등급: 6) }\n화염 저항 +18%\n\
{ 접미어 속성 부여 \"견본\" (등급: 2) }\n번개 저항 +41%";
const LEFT_RING: (&str, usize) = (
    "반지\n아이템 희귀도: 희귀\n폭풍 고리\n금 반지\n--------\n아이템 레벨: 70\n--------\n\
생명력 최대치 +40\n화염 및 냉기 저항 +28%",
    0,
);
const RIGHT_RING: (&str, usize) = (
    "반지\n아이템 희귀도: 희귀\n재앙 손아귀\n금 반지\n--------\n아이템 레벨: 70\n--------\n\
생명력 최대치 +70\n힘 +30",
    1,
);
const NEW_RING: &str = "반지\n아이템 희귀도: 희귀\n혼돈 고리\n금 반지\n--------\n아이템 레벨: 75\n--------\n\
{ 접두어 속성 부여 \"견본\" (등급: 4) }\n생명력 최대치 +62\n\
{ 접미어 속성 부여 \"견본\" (등급: 3) }\n냉기 저항 +35%\n\
{ 접미어 속성 부여 \"견본\" (등급: 5) }\n카오스 저항 +14%";
const OLD_AXE: (&str, usize) = (
    "한손 도끼\n아이템 희귀도: 희귀\n명예의 도끼\n견본 도끼\n--------\n물리 피해: 80-120\n초당 공격 횟수: 1.50",
    0,
);
const OLD_SHIELD: (&str, usize) = (
    "방패\n아이템 희귀도: 희귀\n강철 방패\n견본 방패\n--------\n막기 확률: 26%\n방어도: 318\n--------\n\
생명력 최대치 +38\n냉기 저항 +30%",
    0,
);
const NEW_AXE: &str = "양손 도끼\n아이템 희귀도: 희귀\n재앙 이빨\n견본 도끼\n--------\n물리 피해: 150-250\n\
초당 공격 횟수: 1.50\n--------\n아이템 레벨: 79\n--------\n\
{ 접미어 속성 부여 \"견본\" (등급: 5) }\n힘 +28";

fn gear_menu(saved: &[(&str, usize)], looked_at: &str) -> ItemMenuWindow {
    use exile_core::{
        datapack::{DataPack, NameEntry},
        game::Game,
        gear, item_menu, item_text,
    };

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let mut pack = DataPack::load(&fixtures, Game::Poe1).unwrap();
    for (id, en, ko) in [
        ("Helmet", "Helmets", "투구"),
        ("Shield", "Shields", "방패"),
        ("One Hand Axe", "One Hand Axes", "한손 도끼"),
        ("Two Hand Axe", "Two Hand Axes", "양손 도끼"),
    ] {
        let name = NameEntry {
            en: en.into(),
            ko: ko.into(),
        };
        pack.names.item_classes.insert(id.into(), name);
    }
    let mut gear = gear::SavedGear::new();
    for (text, edit) in saved {
        let clip = format!("아이템 종류: {text}");
        let item = item_text::parse(&clip, &pack).unwrap();
        let view = gear::view(&item, &clip, &pack, &gear).unwrap();
        view.edits()[*edit].clone().apply(&mut gear);
    }
    let clip = format!("아이템 종류: {looked_at}");
    let item = item_text::parse(&clip, &pack).unwrap();
    let menu = item_menu::build(&item, &clip, &pack);
    let labels = menu.entries.into_iter().map(|entry| entry.label.into());
    ItemMenuWindow::new(labels.collect())
        .with_stats(menu.stats)
        .with_mods(mod_rows(&menu.mods))
        .with_gear(gear::view(&item, &clip, &pack, &gear))
}

fn fast_travel_menu() -> ItemMenuWindow {
    ItemMenuWindow::new(
        exile_core::chat_macros::FAST_TRAVEL_DESTINATIONS
            .map(|dest| format!("/{dest}").into())
            .into(),
    )
    .with_title("빠른 이동")
    .with_icon_row()
}

fn search_rows() -> Vec<MenuRow> {
    let mut rows: Vec<MenuRow> = ["이동 속도", "생명력"]
        .into_iter()
        .enumerate()
        .map(|(entry_index, name)| MenuRow::Item {
            list_id: "vendor".into(),
            entry_index,
            name: name.into(),
            category: "상인".into(),
        })
        .collect();
    rows.extend([MenuRow::Separator, MenuRow::GuideSelect, MenuRow::Calibrate]);
    rows
}

fn lab_compass() -> (Compass, Tracker) {
    let rooms = [
        ("견본 방 가", 80., 230., vec![1]),
        ("견본 방 나", 300., 120., vec![0, 2, 3]),
        ("견본 방 다", 520., 60., vec![1, 4]),
        ("견본 방 라", 520., 300., vec![1, 4]),
        ("견본 방 마", 760., 180., vec![2, 3, 5]),
        ("견본 방 바", 1000., 180., vec![4]),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (name, x, y, exits))| Room {
        id: index.to_string(),
        name: name.into(),
        x,
        y,
        exits,
    })
    .collect();
    let compass = Compass {
        date: None,
        difficulty: "Merciless".into(),
        rooms,
    };
    let tracker = Tracker::start(&compass, "labyrinth", Some("견본 방 나"), Some(1));
    (compass, tracker)
}

/// 방을 잇는 선만 그린 견본 지도. 실제 게임 그림은 쓰지 않는다.
fn lab_picture(compass: &Compass, width: u32, height: u32) -> image::RgbaImage {
    let mut picture = image::RgbaImage::from_pixel(width, height, image::Rgba([24, 24, 28, 255]));
    let scale = width as f32 / exile_core::lab::LAYOUT_WIDTH;
    let center = |room: &Room| {
        let (x, y, dim) = exile_core::lab::marker_rect(room, scale);
        (x + dim / 2., y + dim / 2.)
    };
    for room in &compass.rooms {
        let from = center(room);
        for &exit in &room.exits {
            let to = center(&compass.rooms[exit]);
            for step in 0..400 {
                let t = step as f32 / 400.;
                let x = (from.0 + (to.0 - from.0) * t) as u32;
                let y = (from.1 + (to.1 - from.1) * t) as u32;
                picture.put_pixel(x, y, image::Rgba([140, 130, 110, 255]));
            }
        }
    }
    picture
}

fn reward_rows() -> Vec<PricedRow> {
    use exile_core::{datapack::DataPack, game::Game, stash_ninja::RuneQuote};

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = DataPack::load(&fixtures, Game::Poe1).unwrap();
    let quotes = [
        ("완벽한 제왕의 오브", 45., 120),
        ("상위 철 룬", 24., 120),
        ("카오스 오브", 2.5, 120),
        ("미가공 스킬 젬 (19레벨)", 8.5, 90),
    ]
    .map(|(name, value, expires)| (name.into(), RuneQuote { value, expires }));
    let index = PriceIndex::from_quotes(&quotes.into(), &pack, 100);
    let rewards = [
        "3x 완벽한 제왕의 오브",
        "x 상위 철 룬",
        "5x 카오스 오브",
        "1x 미가공 스킬 젬 (19레벨)",
        "미가공 정신력 젬",
        "??",
    ];
    evaluate_rewards(
        rewards
            .into_iter()
            .map(|raw| parse_reward_line(raw, false, &[])),
        &index,
    )
}

/// 화폐 탭을 흉내 낸 장면. 좌표는 900×1080 창 기준이다.
fn stash_frame() -> Frame {
    use exile_core::stash_ninja::{Price, badge_text, price_text};

    let trend = [-8., -3., 2., 12., 9., 7., 4.6].map(Some).to_vec();
    let badges = (0..24)
        .map(|index| Badge {
            x: 60 + (index % 6) * 72,
            y: 190 + (index / 6) * 72,
            width: 62,
            text: match index % 6 {
                4 => format!("{} ", exile_core::stash_ninja::view::NO_PRICE),
                i => {
                    let value = [1.20, 135., 12.5, 24., 0., 0.02][i as usize];
                    let price = Price {
                        units: [Some(value), None, None],
                        ..Price::default()
                    };
                    format!("{} ", badge_text(&price, Unit::Chaos))
                }
            },
            bookmarked: index % 6 == 3,
            missing: index % 6 == 4,
        })
        .collect();
    let buttons = (0..3)
        .map(|index| TabButton {
            x: 60 + index * 150,
            y: 100,
            width: 140,
            height: 40,
            active: index == 0,
        })
        .collect();
    let profiles = [Unit::Chaos, Unit::Exalted, Unit::Divine, Unit::Trend]
        .into_iter()
        .enumerate()
        .map(|(index, unit)| ProfileCell {
            number: index + 1,
            unit,
            top: (index == 0).then_some(180.),
            bot: (index == 0).then_some(0.01),
            active: index == 0,
        })
        .collect();
    let mut league = exile_core::stash_ninja::LeagueLine::default();
    league.text = "견본 리그(12분 전)".into();
    let row = |count, name: &str, price: &str, hovered| BookmarkRow {
        name: name.into(),
        label: format!("{count}x {name}"),
        price: price.into(),
        hovered,
    };
    Frame {
        badges,
        buttons,
        profiles,
        league,
        detail: Some(Detail {
            x: 194,
            y: 334,
            name: "완벽한 제왕의 오브".into(),
            values: [
                (Unit::Chaos, 135.),
                (Unit::Exalted, 45.),
                (Unit::Divine, 0.9),
            ]
            .into_iter()
            .map(|(unit, value)| (unit, format!("{} ", price_text(value))))
            .collect(),
            trend,
            missing: None,
            essence_key: None,
        }),
        bookmarks: Some(BookmarkPanel {
            unit: Unit::Chaos,
            x: 20,
            y: 880,
            width: 300,
            set: 1,
            rows: [
                row(3, "완벽한 제왕의 오브", "405 ", true),
                row(12, "상위 철 룬", "288 ", false),
            ]
            .into(),
            price_width: 80,
            total: Some("693 ".into()),
            regex: Some(Rect {
                x: 20,
                y: 935,
                width: 80,
                height: 17,
            }),
        }),
        profile_bar: (333, 777),
        profile_column: 66,
        font: 16.,
        text_color: None,
        fill_color: None,
        bookmark_text_color: None,
        bookmark_fill_color: None,
    }
}

fn sample_sheet_picture() -> image::RgbaImage {
    let (width, height) = (640u32, 300u32);
    image::RgbaImage::from_fn(width, height, |x, y| {
        let header = y < 40;
        let grid = x % 160 == 0 || y % 40 == 0 || x == width - 1 || y == height - 1;
        let pixel = if grid {
            [90, 84, 70, 255]
        } else if header {
            [58, 48, 32, 255]
        } else if (y / 40) % 2 == 0 {
            [26, 26, 30, 255]
        } else {
            [34, 34, 38, 255]
        };
        image::Rgba(pixel)
    })
}
