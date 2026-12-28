use std::{cell::RefCell, rc::Rc};

use exile_app::ui::icon_set::IconSet;
use exile_core::guide::Icon;
use gpui::{
    Bounds, Context, Img, IntoElement, ParentElement as _, Pixels, Render, Size, Styled as _,
    TestAppContext, Window, div, px, size,
};

struct Cell {
    set: IconSet,
    image: fn(&IconSet) -> Option<Img>,
    bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl Render for Cell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let bounds = self.bounds.clone();
        div()
            .size(px(36.))
            .children((self.image)(&self.set))
            .on_children_prepainted(move |b, _, _| *bounds.borrow_mut() = b)
    }
}

fn measure_tall_icon(
    cx: &mut TestAppContext,
    asset: Icon,
    image: fn(&IconSet) -> Option<Img>,
) -> Size<Pixels> {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    image::RgbaImage::from_pixel(34, 64, image::Rgba([255, 255, 0, 255]))
        .save(dir.join(asset.pack_path()))
        .unwrap();
    let bounds = Rc::new(RefCell::new(Vec::new()));
    let set = IconSet::load(dir);
    let (_, mut cx) = cx.add_window_view(|_, _| Cell {
        set,
        image,
        bounds: bounds.clone(),
    });
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
    bounds.borrow()[0].size
}

#[gpui::test]
fn tall_icon_keeps_square_cell(cx: &mut TestAppContext) {
    let bounds = measure_tall_icon(cx, Icon::Buy, |set| set.image(Icon::Buy, px(36.)));
    assert_eq!(bounds, size(px(36.), px(36.)));
}

#[gpui::test]
fn tall_inline_icon_uses_the_picture_ratio_at_the_given_height(cx: &mut TestAppContext) {
    let size = measure_tall_icon(cx, Icon::QuestItem, |set| {
        set.inline(Icon::QuestItem, px(19.))
    });
    assert_eq!(size.height, px(19.));
    assert!((f32::from(size.width) - 10.).abs() < 1., "{size:?}");
}

#[gpui::test]
fn currency_alignment_follows_the_art_and_stays_inside_the_price_row(cx: &mut TestAppContext) {
    use exile_core::stash_ninja::Unit;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    for (unit, bright_row) in [(Unit::Exalted, 0), (Unit::Chaos, 13), (Unit::Divine, 12)] {
        image::RgbaImage::from_fn(25, 25, |_, y| {
            if y == bright_row {
                image::Rgba([255; 4])
            } else if y == 1 {
                image::Rgba([255, 255, 255, 0])
            } else {
                image::Rgba([0, 0, 0, 255])
            }
        })
        .save(dir.join(unit.icon_path().unwrap()))
        .unwrap();
    }

    let mut top = |image: fn(&IconSet) -> Option<Img>| {
        let bounds = Rc::new(RefCell::new(Vec::new()));
        let (_, cx) = cx.add_window_view(|_, _| Cell {
            set: IconSet::load(dir),
            image,
            bounds: bounds.clone(),
        });
        cx.run_until_parked_with_frame();
        let icon = bounds.borrow()[0];
        assert_eq!(icon.size, size(px(50.), px(50.)));
        icon.top()
    };
    let center = top(|set| set.currency_in_cell(Unit::Exalted, px(50.)));
    assert_eq!(center, px(0.));
    assert_eq!(
        top(|set| set.currency_in_price(Unit::Exalted, px(50.), px(64.))),
        center + px(3.)
    );
    assert_eq!(
        top(|set| set.currency_in_price(Unit::Chaos, px(50.), px(64.))),
        center - px(2.)
    );
    assert_eq!(
        top(|set| set.currency_in_price(Unit::Divine, px(50.), px(64.))),
        center
    );
    assert_eq!(
        top(|set| set.currency_in_price(Unit::Exalted, px(50.), px(52.))),
        center + px(1.)
    );
}
