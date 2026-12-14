use crate::user_interface::i18n::I18n;
use eframe::egui;

pub(super) fn render_tab_about(ui: &mut egui::Ui, i18n: &I18n) {
    ui.heading(i18n.tr("About", "เกี่ยวกับ"));
    ui.add_space(12.0);

    ui.heading("KTranslator");
    ui.label(format!(
        "{} v{}",
        i18n.tr("Version", "เวอร์ชัน"),
        env!("KTRANSLATOR_APP_VERSION")
    ));
    ui.add_space(8.0);
    ui.label(i18n.tr(
        "A Windows screen translator with OCR and an overlay.",
        "โปรแกรมแปลข้อความบนหน้าจอ Windows พร้อม OCR และ overlay",
    ));
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    ui.label(format!(
        "{}: Supawit Kaennak",
        i18n.tr("Developer", "ผู้พัฒนา")
    ));
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{}:", i18n.tr("License", "สัญญาอนุญาต")));
        ui.hyperlink_to(
            "GNU GPL v3.0",
            "https://github.com/SupawitKaennak/KTranslator/blob/main/LICENSE",
        );
    });
    ui.add_space(12.0);

    super::section_header(ui, i18n.tr("Links", "ลิงก์"));
    ui.hyperlink_to("GitHub", "https://github.com/SupawitKaennak/KTranslator");
    ui.hyperlink_to(
        i18n.tr("Report an issue", "แจ้งปัญหา"),
        "https://github.com/SupawitKaennak/KTranslator/issues",
    );
    ui.hyperlink_to(
        i18n.tr("Releases", "รุ่นที่เผยแพร่"),
        "https://github.com/SupawitKaennak/KTranslator/releases",
    );
    ui.hyperlink_to(
        i18n.tr("Third-party licenses", "สัญญาอนุญาตของส่วนประกอบอื่น"),
        "https://github.com/SupawitKaennak/KTranslator/blob/main/docs/third-party-licenses.md",
    );
}
