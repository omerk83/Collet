//! A length the person drags or types in the document's unit, held in millimetres.

use collet_core::shown::Shown;
use eframe::egui;

/// A drag box over `mm` millimetres that reads and takes `shown`'s unit.
pub(crate) fn drag(mm: &mut f64, shown: Shown) -> egui::DragValue<'_> {
    let scale = shown.0.scale();
    egui::DragValue::new(mm)
        .suffix(format!(" {}", shown.symbol()))
        .custom_formatter(move |mm, _| shown.length_number(mm, 1))
        .custom_parser(move |text| {
            let number = text.trim().trim_end_matches(shown.symbol()).trim();
            number.parse::<f64>().ok().map(|x| x * scale)
        })
}
