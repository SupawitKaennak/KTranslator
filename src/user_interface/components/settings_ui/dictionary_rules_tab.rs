use crate::infrastructure::settings::Settings;
use eframe::egui;
use parking_lot::Mutex;
use std::sync::Arc;

#[derive(Default)]
struct TransferState {
    busy: bool,
    result: Option<anyhow::Result<TransferResult>>,
    message: Option<TransferNotice>,
}

enum TransferResult {
    Cancelled,
    Imported(Vec<crate::infrastructure::settings::GlossaryEntry>),
    Exported(usize),
}

pub(super) enum TransferNotice {
    HistoryExported(usize),
    HistoryImported(usize, usize),
    HistoryImportError(String),
    HistoryError(String),
    DictionaryExported(usize),
    DictionaryImported(usize, usize),
    DictionaryError(String),
}

impl TransferNotice {
    pub(super) fn format(&self, i18n: &crate::user_interface::i18n::I18n) -> (bool, String) {
        match self {
            Self::HistoryExported(count) => (
                false,
                format!(
                    "{} {count}",
                    i18n.tr("Exported history entries:", "ส่งออกประวัติแล้ว:")
                ),
            ),
            Self::HistoryImported(added, skipped) => (
                false,
                if i18n.is_thai {
                    format!("นำเข้าประวัติ {added} รายการ; คงรายการเดิมหรือรายการซ้ำ {skipped} รายการ")
                } else {
                    format!(
                        "Imported {added} history entries; kept {skipped} existing or duplicate entries."
                    )
                },
            ),
            Self::HistoryImportError(error) => (
                true,
                format!(
                    "{}: {}",
                    i18n.tr("History import failed", "นำเข้าประวัติไม่สำเร็จ"),
                    i18n.error(error)
                ),
            ),
            Self::HistoryError(error) => (
                true,
                format!(
                    "{}: {}",
                    i18n.tr("History transfer failed", "นำเข้าหรือส่งออกประวัติไม่สำเร็จ"),
                    i18n.error(error)
                ),
            ),
            Self::DictionaryExported(count) => (
                false,
                format!(
                    "{} {count}",
                    i18n.tr("Exported dictionary entries:", "ส่งออกคำศัพท์แล้ว:")
                ),
            ),
            Self::DictionaryImported(added, skipped) => (
                false,
                if i18n.is_thai {
                    format!("นำเข้า {added} รายการ; คงรายการเดิมหรือรายการซ้ำ {skipped} รายการ")
                } else {
                    format!(
                        "Imported {added} entries; kept {skipped} existing or duplicate entries."
                    )
                },
            ),
            Self::DictionaryError(error) => (
                true,
                format!(
                    "{}: {}",
                    i18n.tr("Dictionary transfer failed", "นำเข้าหรือส่งออกพจนานุกรมไม่สำเร็จ"),
                    i18n.error(error)
                ),
            ),
        }
    }
}

fn render_dictionary_transfer(ui: &mut egui::Ui, settings: &mut Settings) {
    let i18n = crate::user_interface::i18n::get_i18n(settings.ui_language);
    let id = egui::Id::new("dictionary_transfer_state");
    let state = ui.ctx().data_mut(|data| {
        data.get_temp::<Arc<Mutex<TransferState>>>(id)
            .unwrap_or_else(|| {
                let state = Arc::new(Mutex::new(TransferState::default()));
                data.insert_temp(id, state.clone());
                state
            })
    });
    {
        let mut state = state.lock();
        if let Some(result) = state.result.take() {
            state.busy = false;
            state.message = match result {
                Ok(TransferResult::Cancelled) => None,
                Ok(TransferResult::Exported(count)) => {
                    Some(TransferNotice::DictionaryExported(count))
                }
                Ok(TransferResult::Imported(entries)) => {
                    let (added, skipped) = super::dictionary_transfer::merge_entries(
                        &mut settings.glossary_entries,
                        entries,
                    );
                    Some(TransferNotice::DictionaryImported(added, skipped))
                }
                Err(error) => Some(TransferNotice::DictionaryError(format!("{error:#}"))),
            };
        }
    }
    ui.horizontal(|ui| {
        let busy = state.lock().busy;
        let import = ui
            .add_enabled(
                !busy,
                egui::Button::new(i18n.tr("Import dictionary…", "นำเข้าพจนานุกรม…")),
            )
            .clicked();
        let export = ui
            .add_enabled(
                !busy,
                egui::Button::new(i18n.tr("Export dictionary…", "ส่งออกพจนานุกรม…")),
            )
            .clicked();
        if import || export {
            let snapshot = if export {
                settings.glossary_entries.clone()
            } else {
                Vec::new()
            };
            let state = state.clone();
            let ctx = ui.ctx().clone();
            #[cfg(target_os = "windows")]
            let owner = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize
            };
            #[cfg(not(target_os = "windows"))]
            let owner = 0isize;
            {
                let mut state = state.lock();
                state.busy = true;
                state.message = None;
            }
            std::thread::spawn(move || {
                let result = (|| {
                    let Some(path) =
                        super::dictionary_transfer::choose_file(export, owner, i18n.is_thai)?
                    else {
                        return Ok(TransferResult::Cancelled);
                    };
                    if export {
                        super::dictionary_transfer::write_dictionary(&path, &snapshot)?;
                        Ok(TransferResult::Exported(snapshot.len()))
                    } else {
                        Ok(TransferResult::Imported(
                            super::dictionary_transfer::read_dictionary(&path)?,
                        ))
                    }
                })();
                state.lock().result = Some(result);
                ctx.request_repaint();
            });
        }
        if busy {
            ui.spinner();
        }
    });
    if let Some(notice) = &state.lock().message {
        let (error, message) = notice.format(i18n);
        if error {
            ui.colored_label(egui::Color32::LIGHT_RED, message);
        } else {
            ui.label(message);
        }
    }
    ui.small(i18n.tr("JSON includes glossary and translation memory. Import keeps existing entries with the same type and source.", "ไฟล์ JSON รวมพจนานุกรมและ Translation Memory การนำเข้าจะรักษารายการชนิดและต้นฉบับเดียวกันไว้"));
}

fn regex_type_label(
    kind: &crate::infrastructure::settings::RegexRuleType,
    i18n: &crate::user_interface::i18n::I18n,
) -> &'static str {
    use crate::infrastructure::settings::RegexRuleType::*;
    match kind {
        Ignore => i18n.tr("Ignore (Strip pattern)", "ละเว้น (ลบข้อความที่ตรง)"),
        PreTranslation => i18n.tr(
            "PreTranslation (Replace before AI)",
            "ก่อนแปล (แทนข้อความก่อนส่ง)",
        ),
        Protected => i18n.tr("Protected (Mask word from AI)", "ป้องกัน (ซ่อนคำจากตัวแปล)"),
        Replace => i18n.tr("Replace (General cleanup)", "แทนข้อความทั่วไป"),
        Split => i18n.tr("Split (Match -> Newline)", "แยกบรรทัดเมื่อพบข้อความ"),
        PostTranslation => i18n.tr("PostTranslation (Repair output)", "หลังแปล (แก้ผลลัพธ์)"),
    }
}

fn glossary_type_label(
    kind: &crate::infrastructure::settings::GlossaryType,
    i18n: &crate::user_interface::i18n::I18n,
) -> &'static str {
    use crate::infrastructure::settings::GlossaryType::*;
    match kind {
        CharacterName => i18n.gloss_char_name,
        GameTerminology => i18n.gloss_game_term,
        SlangJargon => i18n.gloss_slang,
        ProtectedWord => i18n.gloss_protected,
        PhraseOverride => i18n.gloss_phrase,
        TranslationMemory => i18n.gloss_tm,
    }
}

pub fn render_tab_custom_rules(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
) {
    ui.heading(i18n.tab_custom_rules);
    ui.add_space(8.0);

    super::translation_history_tab::render_translation_history(ui, settings);
    ui.separator();
    ui.add_space(8.0);

    // ── Regex Engine ──
    super::section_header(ui, i18n.txt_regex);
    ui.label(egui::RichText::new(i18n.regex_adv_desc).italics());
    ui.add_space(6.0);

    let mut remove_idx = None;

    for (idx, rule) in settings.regex_rules.iter_mut().enumerate() {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut rule.enabled, format!("#{idx}"));

                egui::ComboBox::from_id_salt(format!("type_{idx}"))
                    .selected_text(regex_type_label(&rule.rule_type, i18n))
                    .show_ui(ui, |ui| {
                        use crate::infrastructure::settings::RegexRuleType::*;
                        ui.selectable_value(
                            &mut rule.rule_type,
                            Ignore,
                            i18n.tr("Ignore (Strip pattern)", "ละเว้น (ลบข้อความที่ตรง)"),
                        );
                        ui.selectable_value(
                            &mut rule.rule_type,
                            PreTranslation,
                            i18n.tr(
                                "PreTranslation (Replace before AI)",
                                "ก่อนแปล (แทนข้อความก่อนส่ง)",
                            ),
                        );
                        ui.selectable_value(
                            &mut rule.rule_type,
                            Protected,
                            i18n.tr("Protected (Mask word from AI)", "ป้องกัน (ซ่อนคำจากตัวแปล)"),
                        );
                        ui.selectable_value(
                            &mut rule.rule_type,
                            Replace,
                            i18n.tr("Replace (General cleanup)", "แทนข้อความทั่วไป"),
                        );
                        ui.selectable_value(
                            &mut rule.rule_type,
                            Split,
                            i18n.tr("Split (Match -> Newline)", "แยกบรรทัดเมื่อพบข้อความ"),
                        );
                        ui.selectable_value(
                            &mut rule.rule_type,
                            PostTranslation,
                            i18n.tr("PostTranslation (Repair output)", "หลังแปล (แก้ผลลัพธ์)"),
                        );
                    });

                if ui.button("🗑").clicked() {
                    remove_idx = Some(idx);
                }
            });

            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.pattern));
                ui.add(egui::TextEdit::singleline(&mut rule.pattern).desired_width(140.0));

                let requires_replacement = !matches!(
                    rule.rule_type,
                    crate::infrastructure::settings::RegexRuleType::Ignore
                        | crate::infrastructure::settings::RegexRuleType::Split
                        | crate::infrastructure::settings::RegexRuleType::Protected
                );

                if requires_replacement {
                    ui.label(format!("{}:", i18n.replace));
                    ui.add(egui::TextEdit::singleline(&mut rule.replacement).desired_width(100.0));
                }
            });
        });
        ui.add_space(4.0);
    }

    if let Some(idx) = remove_idx {
        settings.regex_rules.remove(idx);
    }

    if ui.button(i18n.add_regex).clicked() {
        settings
            .regex_rules
            .push(crate::infrastructure::settings::RegexRule {
                enabled: true,
                pattern: String::new(),
                replacement: String::new(),
                rule_type: crate::infrastructure::settings::RegexRuleType::PreTranslation,
            });
    }

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(8.0);

    // ── Glossary / Custom Dictionary ──
    super::section_header(
        ui,
        i18n.tr(
            "Custom Dictionary / Glossary Engine",
            "พจนานุกรมและคำศัพท์ที่กำหนดเอง",
        ),
    );
    ui.label(egui::RichText::new(i18n.gloss_adv_desc).italics());
    render_dictionary_transfer(ui, settings);
    ui.add_space(6.0);

    let mut remove_gloss_idx = None;

    for (idx, entry) in settings.glossary_entries.iter_mut().enumerate() {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut entry.enabled, format!("#{idx}"));

                egui::ComboBox::from_id_salt(format!("gtype_{idx}"))
                    .selected_text(glossary_type_label(&entry.entry_type, i18n))
                    .show_ui(ui, |ui| {
                        use crate::infrastructure::settings::GlossaryType::*;
                        ui.selectable_value(
                            &mut entry.entry_type,
                            CharacterName,
                            i18n.gloss_char_name,
                        );
                        ui.selectable_value(
                            &mut entry.entry_type,
                            GameTerminology,
                            i18n.gloss_game_term,
                        );
                        ui.selectable_value(&mut entry.entry_type, SlangJargon, i18n.gloss_slang);
                        ui.selectable_value(
                            &mut entry.entry_type,
                            ProtectedWord,
                            i18n.gloss_protected,
                        );
                        ui.selectable_value(
                            &mut entry.entry_type,
                            PhraseOverride,
                            i18n.gloss_phrase,
                        );
                        ui.selectable_value(
                            &mut entry.entry_type,
                            TranslationMemory,
                            i18n.gloss_tm,
                        );
                    });

                ui.label(format!("{}:", i18n.prio));
                ui.add(egui::DragValue::new(&mut entry.priority).range(0..=100));

                if ui.button("🗑").clicked() {
                    remove_gloss_idx = Some(idx);
                }
            });

            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.source));
                ui.add(egui::TextEdit::singleline(&mut entry.source).desired_width(120.0));

                ui.label(format!("{}:", i18n.target));
                ui.add(egui::TextEdit::singleline(&mut entry.target).desired_width(120.0));
            });
        });
        ui.add_space(4.0);
    }

    if let Some(idx) = remove_gloss_idx {
        settings.glossary_entries.remove(idx);
    }

    if ui.button(i18n.add_glossary).clicked() {
        settings
            .glossary_entries
            .push(crate::infrastructure::settings::GlossaryEntry {
                enabled: true,
                source: String::new(),
                target: String::new(),
                entry_type: crate::infrastructure::settings::GlossaryType::GameTerminology,
                priority: 10,
            });
    }
}

#[cfg(test)]
mod localization_tests {
    use super::*;
    use crate::infrastructure::settings::UiLanguage;
    use crate::user_interface::i18n::get_i18n;

    #[test]
    fn transfer_notice_changes_language_without_losing_counts_or_error_details() {
        let notice = TransferNotice::HistoryImported(3, 2);
        assert_eq!(
            notice.format(get_i18n(UiLanguage::English)).1,
            "Imported 3 history entries; kept 2 existing or duplicate entries."
        );
        assert_eq!(
            notice.format(get_i18n(UiLanguage::Thai)).1,
            "นำเข้าประวัติ 3 รายการ; คงรายการเดิมหรือรายการซ้ำ 2 รายการ"
        );
        let error = TransferNotice::DictionaryError("Invalid dictionary JSON: line 1".into());
        let thai = error.format(get_i18n(UiLanguage::Thai));
        assert!(thai.0);
        assert!(thai.1.contains("ไฟล์ JSON ของพจนานุกรมไม่ถูกต้อง"));
        assert!(thai.1.contains("line 1"));
    }
}
