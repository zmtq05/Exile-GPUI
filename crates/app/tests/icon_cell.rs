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
    case: &str,
    asset: Icon,
    image: fn(&IconSet) -> Option<Img>,
) -> Size<Pixels> {
    let dir = std::env::temp_dir().join(format!("guide-icon-{case}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    image::RgbaImage::from_pixel(34, 64, image::Rgba([255, 255, 0, 255]))
        .save(dir.join(asset.pack_path()))
        .unwrap();
    let bounds = Rc::new(RefCell::new(Vec::new()));
    let set = IconSet::load(&dir);
    let (_, cx) = cx.add_window_view(|_, _| Cell {
        set,
        image,
        bounds: bounds.clone(),
    });
    // The file decodes on the background executor, then the view lays out again.
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    std::fs::remove_dir_all(dir).unwrap();
    bounds.borrow()[0].size
}

/// A character-settings gem icon stays square even if the source art is tall.
#[gpui::test]
fn tall_icon_keeps_square_cell(cx: &mut TestAppContext) {
    let bounds = measure_tall_icon(cx, "cell", Icon::Buy, |set| set.image(Icon::Buy, px(36.)));
    assert_eq!(bounds, size(px(36.), px(36.)));
}

#[gpui::test]
fn tall_inline_icon_uses_the_picture_ratio_at_the_given_height(cx: &mut TestAppContext) {
    let size = measure_tall_icon(cx, "inline", Icon::QuestItem, |set| {
        set.inline(Icon::QuestItem, px(19.))
    });
    assert_eq!(size.height, px(19.));
    assert!((f32::from(size.width) - 10.).abs() < 1., "{size:?}");
}
