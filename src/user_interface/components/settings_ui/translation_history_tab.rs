use super::dictionary_rules_tab::TransferNotice;
use crate::infrastructure::settings::Settings;
use eframe::egui;
use parking_lot::Mutex;
use std::sync::Arc;

#[derive(Default)]
struct HistoryTransferState {
    busy: bool,
    result: Option<anyhow::Result<HistoryTransferResult>>,
    message: Option<TransferNotice>,
}

enum HistoryTransferResult {
    Cancelled,
    Imported(Vec<crate::infrastructure::translation_history::HistoryEntry>),
    Exported(usize),
}

#[derive(Clone)]
enum HistoryNotice {
    Deleted(usize),
    Approved(usize),
}

impl HistoryNotice {
    fn format(&self, i18n: &crate::user_interface::i18n::I18n) -> String {
        match self {
            Self::Deleted(count) => {
                format!("{} {count}", i18n.tr("Deleted entries:", "ลบรายการแล้ว:"))
            }
            Self::Approved(count) => {
                format!("{} {count}", i18n.tr("Approved entries:", "อนุมัติรายการแล้ว:"))
            }
        }
    }
}

fn render_history_transfer(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    history: &'static Mutex<crate::infrastructure::translation_history::History>,
) {
    let i18n = crate::user_interface::i18n::get_i18n(settings.ui_language);
    let id = egui::Id::new("history_transfer_state");
    let state = ui.ctx().data_mut(|d| {
        d.get_temp::<Arc<Mutex<HistoryTransferState>>>(id)
            .unwrap_or_else(|| {
                let state = Arc::new(Mutex::new(HistoryTransferState::default()));
                d.insert_temp(id, state.clone());
                state
            })
    });
    {
        let mut state = state.lock();
        if let Some(result) = state.result.take() {
            state.busy = false;
            state.message = match result {
                Ok(HistoryTransferResult::Cancelled) => None,
                Ok(HistoryTransferResult::Exported(count)) => {
                    Some(TransferNotice::HistoryExported(count))
                }
                Ok(HistoryTransferResult::Imported(entries)) => {
                    match crate::infrastructure::history_recorder::flush_pending()
                        .and_then(|()| history.lock().import(entries))
                    {
                        Ok((added, skipped)) => {
                            if added > 0 {
                                settings.translation_history_revision =
                                    settings.translation_history_revision.wrapping_add(1);
                            }
                            Some(TransferNotice::HistoryImported(added, skipped))
                        }
                        Err(error) => {
                            Some(TransferNotice::HistoryImportError(format!("{error:#}")))
                        }
                    }
                }
                Err(error) => Some(TransferNotice::HistoryError(format!("{error:#}"))),
            };
        }
    }
    ui.horizontal(|ui| {
        let busy = state.lock().busy;
        let import = ui
            .add_enabled(
                !busy,
                egui::Button::new(i18n.tr("Import history…", "นำเข้าประวัติ…")),
            )
            .clicked();
        let export = ui
            .add_enabled(
                !busy,
                egui::Button::new(i18n.tr("Export history…", "ส่งออกประวัติ…")),
            )
            .clicked();
        if import || export {
            let snapshot = if export {
                if let Err(error) = crate::infrastructure::history_recorder::flush_pending() {
                    state.lock().message = Some(TransferNotice::HistoryError(format!("{error:#}")));
                    return;
                }
                history.lock().snapshot()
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
                    let Some(path) = super::dictionary_transfer::choose_file_named(
                        export,
                        owner,
                        "ktranslator-history.json",
                        i18n.is_thai,
                    )?
                    else {
                        return Ok(HistoryTransferResult::Cancelled);
                    };
                    if export {
                        let count = snapshot.len();
                        crate::infrastructure::translation_history::export_backup(&path, snapshot)?;
                        Ok(HistoryTransferResult::Exported(count))
                    } else {
                        Ok(HistoryTransferResult::Imported(
                            crate::infrastructure::translation_history::read_backup(&path)?,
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
    ui.small(i18n.tr(
        "History backup includes approved status; import keeps existing entries.",
        "ไฟล์สำรองเก็บสถานะอนุมัติ และการนำเข้าจะรักษารายการเดิมไว้",
    ));
}

fn history_edit_id(entry: &crate::infrastructure::translation_history::HistoryEntry) -> egui::Id {
    egui::Id::new((
        "translation_history_edit",
        &entry.source_lang,
        &entry.target_lang,
        &entry.source,
    ))
}

fn delete_history_entries(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    history: &Mutex<crate::infrastructure::translation_history::History>,
    selection: Option<&std::collections::HashSet<egui::Id>>,
) -> anyhow::Result<std::collections::HashSet<egui::Id>> {
    crate::infrastructure::history_recorder::flush_pending()?;
    let mut history = history.lock();
    let entries: Vec<_> = history
        .snapshot()
        .into_iter()
        .filter(|entry| selection.is_none_or(|ids| ids.contains(&history_edit_id(entry))))
        .collect();
    let count = history.remove_many(&entries)?;
    drop(history);
    let removed: std::collections::HashSet<_> = entries.iter().map(history_edit_id).collect();
    if count > 0 {
        settings.translation_history_revision =
            settings.translation_history_revision.wrapping_add(1);
    }
    ui.ctx().data_mut(|data| {
        for id in &removed {
            data.remove::<String>(*id);
        }
        data.remove::<String>(egui::Id::new("translation_history_error"));
        data.insert_temp(
            egui::Id::new("translation_history_notice"),
            HistoryNotice::Deleted(count),
        );
    });
    ui.ctx().request_repaint();
    Ok(removed)
}

pub(super) fn render_translation_history(ui: &mut egui::Ui, settings: &mut Settings) {
    let i18n = crate::user_interface::i18n::get_i18n(settings.ui_language);
    egui::CollapsingHeader::new(i18n.tr("Translation History", "ประวัติคำแปล"))
        .id_salt("translation_history")
        .default_open(false)
        .show(ui, |ui| {
            ui.small(i18n.tr("Manage new history recording in General. Existing approved entries can be reused when text and language pair match exactly; contextual translation does not reuse history.", "เปิดหรือปิดการบันทึกประวัติใหม่ได้ที่ General รายการที่อนุมัติแล้วยังใช้ซ้ำได้เมื่อตรงทั้งข้อความและคู่ภาษา และจะไม่ใช้ประวัติซ้ำเมื่อเปิดการแปลตามบริบท"));
            let history = match crate::infrastructure::translation_history::shared() {
                Ok(history) => history,
                Err(error) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, format!("{}: {}", i18n.tr("History unavailable", "ไม่สามารถเปิดประวัติ"), i18n.error(error)));
                    return;
                }
            };
            render_history_transfer(ui, settings, history);
            let search_id = egui::Id::new("translation_history_search");
            let mut search = ui.ctx().data_mut(|d| d.get_temp::<String>(search_id).unwrap_or_default());
            ui.horizontal(|ui| {
                ui.label(i18n.tr("Search:", "ค้นหา:"));
                ui.text_edit_singleline(&mut search);
            });
            ui.ctx().data_mut(|d| d.insert_temp(search_id, search.clone()));
            let show_approved_id = egui::Id::new("translation_history_show_approved");
            let mut show_approved = ui.ctx().data_mut(|d| d.get_temp::<bool>(show_approved_id).unwrap_or(false));
            ui.checkbox(&mut show_approved, i18n.tr("Show approved entries", "แสดงรายการที่อนุมัติแล้ว"));
            ui.ctx().data_mut(|d| d.insert_temp(show_approved_id, show_approved));
            let (entries, count, pending, write_error) = {
                let h = history.lock();
                (h.recent_filtered(&search, 50, !show_approved), h.len(), h.pending_count(&search), h.error().map(str::to_owned))
            };
            if let Some(error) = write_error { ui.colored_label(egui::Color32::LIGHT_RED, i18n.error(&error)); }
            ui.small(if i18n.is_thai { format!("บันทึก {count} รายการ · ตรงคำค้นและรอตรวจ {pending} รายการ · แสดงสูงสุด 50 รายการ") } else { format!("{count} saved entries · {pending} matching entries need review · showing up to 50.") });
            let selection_id = egui::Id::new("translation_history_selection");
            let mut selected = ui.ctx().data_mut(|d| d.get_temp::<std::collections::HashSet<egui::Id>>(selection_id).unwrap_or_default());
            let confirm_id = egui::Id::new("translation_history_confirm_clear");
            let mut confirm_clear = ui.ctx().data_mut(|d| d.get_temp::<bool>(confirm_id).unwrap_or(false));
            let mut removed_ids = std::collections::HashSet::new();
            ui.horizontal(|ui| {
                if ui.add_enabled(!selected.is_empty(), egui::Button::new(format!("{} ({})", i18n.tr("Delete selected", "ลบรายการที่เลือก"), selected.len()))).clicked() {
                    match delete_history_entries(ui, settings, history, Some(&selected)) {
                        Ok(removed) => { removed_ids.extend(removed); selected.clear(); },
                        Err(error) => ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("translation_history_error"), format!("{error:#}"))),
                    }
                }
                if ui.add_enabled(count > 0, egui::Button::new(i18n.tr("Clear all history…", "ล้างประวัติทั้งหมด…"))).clicked() { confirm_clear = true; }
            });
            if !selected.is_empty() { ui.small(i18n.tr("Selected entries stay selected when searching or hiding approved entries.", "รายการที่เลือกยังคงถูกเลือกเมื่อค้นหาหรือซ่อนรายการที่อนุมัติแล้ว")); }
            if confirm_clear {
                ui.label(i18n.tr("Delete all history, including approved entries and entries hidden by the search?", "ลบประวัติทั้งหมด รวมถึงรายการที่อนุมัติแล้วและรายการที่ซ่อนจากการค้นหาใช่หรือไม่?"));
                ui.horizontal(|ui| {
                    if ui.button(i18n.tr("Confirm clear all", "ยืนยันล้างทั้งหมด")).clicked() {
                        match delete_history_entries(ui, settings, history, None) {
                            Ok(removed) => { removed_ids.extend(removed); selected.clear(); confirm_clear = false; },
                            Err(error) => ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("translation_history_error"), format!("{error:#}"))),
                        }
                    }
                    if ui.button(i18n.tr("Cancel", "ยกเลิก")).clicked() { confirm_clear = false; }
                });
            }
            ui.ctx().data_mut(|d| d.insert_temp(confirm_id, confirm_clear));
            if ui.add_enabled(pending > 0, egui::Button::new(format!("{} ({pending})", i18n.tr("Approve all matching", "อนุมัติทุกรายการที่ตรงคำค้น"))))
                .on_hover_text(i18n.tr("Approves every pending entry matching the search, including entries outside the visible 50. Unsaved edits are included.", "อนุมัติรายการที่รอตรวจทั้งหมดซึ่งตรงกับคำค้น รวมรายการนอก 50 รายการที่แสดง และใช้ข้อความที่แก้ไขไว้"))
                .clicked()
            {
                if let Err(error) = crate::infrastructure::history_recorder::flush_pending() {
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("translation_history_error"), format!("{error:#}")));
                    return;
                }
                let matching = history.lock().recent_filtered(&search, usize::MAX, true);
                let reviews: Vec<_> = ui.ctx().data_mut(|data| matching.into_iter().map(|entry| {
                    let draft = data.get_temp::<String>(history_edit_id(&entry)).unwrap_or_else(|| entry.translation.clone());
                    (entry, draft)
                }).collect());
                match history.lock().approve_many(&reviews) {
                    Ok(count) => {
                        if count > 0 { settings.translation_history_revision = settings.translation_history_revision.wrapping_add(1); }
                        ui.ctx().data_mut(|data| {
                            data.remove::<String>(egui::Id::new("translation_history_error"));
                            data.insert_temp(egui::Id::new("translation_history_notice"), HistoryNotice::Approved(count));
                        });
                        ui.ctx().request_repaint();
                    }
                    Err(error) => ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("translation_history_error"), format!("{error:#}"))),
                }
            }
            ui.small(i18n.tr("Approves all pending entries matching the search, including those not currently shown.", "อนุมัติรายการที่รอตรวจทั้งหมดซึ่งตรงกับคำค้น รวมรายการที่ไม่ได้แสดง"));
            ui.small(i18n.tr("Deleted text will not be saved again until the app is restarted. Existing exported backups are unchanged.", "ข้อความที่ลบจะไม่ถูกบันทึกอีกจนกว่าจะเปิดโปรแกรมใหม่ ไฟล์สำรองที่ส่งออกไว้จะไม่เปลี่ยน"));
            if let Some(notice) = ui.ctx().data_mut(|d| d.get_temp::<HistoryNotice>(egui::Id::new("translation_history_notice"))) { ui.label(notice.format(i18n)); }
            for entry in entries {
                let edit_id = history_edit_id(&entry);
                if removed_ids.contains(&edit_id) { continue; }
                let mut draft = ui.ctx().data_mut(|d| d.get_temp::<String>(edit_id).unwrap_or_else(|| entry.translation.clone()));
                ui.group(|ui| {
                    let mut is_selected = selected.contains(&edit_id);
                    if ui.checkbox(&mut is_selected, i18n.tr("Select for deletion", "เลือกเพื่อลบ")).changed() {
                        if is_selected { selected.insert(edit_id); } else { selected.remove(&edit_id); }
                    }
                    ui.label(format!("{} → {} · {}", entry.source_lang, entry.target_lang, if entry.approved { i18n.tr("Approved", "อนุมัติแล้ว") } else { i18n.tr("Needs review", "รอตรวจ") }));
                    ui.label(&entry.source);
                    ui.add(egui::TextEdit::multiline(&mut draft).desired_rows(2).desired_width(f32::INFINITY));
                    ui.horizontal(|ui| {
                        let approve = ui.button(i18n.tr("Save & use", "บันทึกและใช้ซ้ำ")).clicked();
                        let keep = ui.button(i18n.tr("Save without reuse", "บันทึกโดยไม่ใช้ซ้ำ")).clicked();
                        if approve || keep {
                            match history.lock().review(&entry, &draft, approve) {
                                Ok(()) => {
                                    settings.translation_history_revision = settings.translation_history_revision.wrapping_add(1);
                                    ui.ctx().data_mut(|d| d.remove::<String>(egui::Id::new("translation_history_error")));
                                }
                                Err(error) => ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("translation_history_error"), format!("{error:#}"))),
                            }
                        }
                        if ui.button(i18n.tr("Delete", "ลบ")).clicked() {
                            let ids = std::collections::HashSet::from([edit_id]);
                            match delete_history_entries(ui, settings, history, Some(&ids)) {
                                Ok(removed) => { removed_ids.extend(removed); selected.remove(&edit_id); },
                                Err(error) => ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("translation_history_error"), format!("{error:#}"))),
                            }
                        }
                    });
                });
                if !removed_ids.contains(&edit_id) { ui.ctx().data_mut(|d| d.insert_temp(edit_id, draft)); }
            }
            ui.ctx().data_mut(|d| d.insert_temp(selection_id, selected));
            if let Some(error) = ui.ctx().data_mut(|d| d.get_temp::<String>(egui::Id::new("translation_history_error"))) {
                ui.colored_label(egui::Color32::LIGHT_RED, i18n.error(&error));
            }
        });
}
