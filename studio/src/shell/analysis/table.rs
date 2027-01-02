use super::{Comparison, Report, bytes, egui};
use studio_core::analysis::{Change, Package};

struct Row {
    cells: [String; 6],
    search: String,
    tooltip: String,
    size: Option<u64>,
    change: Option<Change>,
    largest: bool,
}

fn description(p: &Package) -> String {
    let size = p
        .details
        .installed_bytes
        .map(|n| format!("{n} B"))
        .unwrap_or_else(|| "Unknown size".into());
    format!(
        "{} ({})  {size}\nRecipe  {}\nDependencies  {}",
        p.version,
        p.architecture,
        p.details.recipe.as_deref().unwrap_or("Unknown"),
        p.details.dependencies.as_deref().unwrap_or("Unknown")
    )
}

#[derive(Default)]
pub(super) struct Table {
    rows: Vec<Row>,
    visible: Vec<usize>,
    column: usize,
    descending: bool,
    query: String,
    changes_only: bool,
    comparing: bool,
}

impl Table {
    pub(super) fn new(
        report: &Report,
        old: Option<&Report>,
        comparison: Option<&Comparison>,
    ) -> Self {
        let Some(packages) = &report.packages else {
            return Self::default();
        };
        let changes = comparison.and_then(|diff| diff.packages.as_ref());
        let previous = old.and_then(|r| r.packages.as_ref());
        let mut table = Self {
            column: 2,
            descending: true,
            comparing: changes.is_some(),
            ..Default::default()
        };
        let names: Box<dyn Iterator<Item = &String> + '_> = match changes {
            Some(map) => Box::new(map.keys()),
            None => Box::new(packages.keys()),
        };
        for name in names {
            let before = previous.and_then(|map| map.get(name));
            let after = packages.get(name);
            let package = after.or(before).expect("package in compared inventory");
            let change = changes.map(|map| map[name]);
            let size = package.details.installed_bytes;
            let cells = [
                name.clone(),
                package.version.clone(),
                size.map(bytes).unwrap_or_else(|| "Unknown".into()),
                package
                    .details
                    .recipe
                    .clone()
                    .unwrap_or_else(|| "Unknown".into()),
                package
                    .details
                    .dependencies
                    .clone()
                    .unwrap_or_else(|| "Unknown".into()),
                change.map(|c| format!("{c:?}")).unwrap_or_default(),
            ];
            let mut tooltip = name.clone();
            for (label, item) in [("Report", after), ("Baseline", before)] {
                if let Some(item) = item {
                    tooltip.push_str(&format!("\n{label}  {}", description(item)));
                }
            }
            let search = cells.join(" ").to_lowercase();
            table.rows.push(Row {
                cells,
                search,
                tooltip,
                size,
                change,
                largest: false,
            });
        }
        table.refresh();
        for index in table
            .visible
            .iter()
            .copied()
            .filter(|i| {
                let row = &table.rows[*i];
                row.change != Some(Change::Removed) && row.size.is_some_and(|s| s > 0)
            })
            .take(5)
            .collect::<Vec<_>>()
        {
            table.rows[index].largest = true;
        }
        table
    }

    fn refresh(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.visible = (0..self.rows.len())
            .filter(|i| {
                let row = &self.rows[*i];
                (!self.changes_only || row.change != Some(Change::Unchanged))
                    && row.search.contains(&query)
            })
            .collect();
        self.visible.sort_unstable_by(|a, b| {
            let (a, b) = (&self.rows[*a], &self.rows[*b]);
            let order = if self.column == 2 {
                a.size.cmp(&b.size)
            } else {
                a.cells[self.column].cmp(&b.cells[self.column])
            };
            let order = if self.descending {
                order.reverse()
            } else {
                order
            };
            order.then(a.cells[0].cmp(&b.cells[0]))
        });
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) {
        if self.rows.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(egui::TextEdit::singleline(&mut self.query).hint_text("Search packages"))
                .changed()
            {
                self.refresh();
            }
            if self.comparing
                && ui
                    .checkbox(&mut self.changes_only, "Changes only")
                    .changed()
            {
                self.refresh();
            }
            ui.label(format!("{} rows", self.visible.len()));
            ui.weak("Largest packages in bold");
        });
        if self.visible.is_empty() {
            ui.label("No matching packages");
            return;
        }
        let count = if self.comparing { 6 } else { 5 };
        let width = ui.available_width()
            - ui.spacing().item_spacing.x * count as f32
            - ui.spacing().scroll.allocated_width();
        let widths = [
            0.22,
            0.14,
            0.14,
            0.16,
            if self.comparing { 0.20 } else { 0.34 },
            0.14,
        ]
        .map(|f| width * f);
        let height = ui.spacing().interact_size.y;
        ui.horizontal(|ui| {
            for (column, name) in [
                "Package",
                "Version",
                "Installed",
                "Recipe",
                "Dependencies",
                "Change",
            ]
            .into_iter()
            .take(count)
            .enumerate()
            {
                let arrow = if column != self.column {
                    ""
                } else if self.descending {
                    " ↓"
                } else {
                    " ↑"
                };
                if ui
                    .add_sized(
                        [widths[column], height],
                        egui::Button::new(format!("{name}{arrow}")).truncate(),
                    )
                    .clicked()
                {
                    self.descending = if self.column == column {
                        !self.descending
                    } else {
                        column == 2
                    };
                    self.column = column;
                    self.refresh();
                }
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("image-packages")
            .max_height(ui.ctx().content_rect().height() * 0.34)
            .show_rows(ui, height, self.visible.len(), |ui, range| {
                for index in &self.visible[range] {
                    let row = &self.rows[*index];
                    ui.horizontal(|ui| {
                        for (cell, width) in row.cells.iter().zip(widths).take(count) {
                            let mut text = egui::RichText::new(cell);
                            if row.largest {
                                text = text.strong();
                            }
                            ui.add_sized([width, height], egui::Label::new(text).truncate())
                                .on_hover_text(&row.tooltip);
                        }
                    });
                }
            });
    }
}

#[test]
fn largest_first_search_and_changes_only() {
    let old:Report=serde_json::from_value(serde_json::json!({
        "publication":"1","target":"qemu","profile":"dev","warnings":[],
        "images":{},"packages":{
            "small":{"architecture":"all","version":"1","installed_bytes":800},
            "large":{"architecture":"all","version":"2","installed_bytes":2048,"dependencies":"libfoo"},
            "removed":{"architecture":"all","version":"1","installed_bytes":300}
        }
    })).unwrap();
    let mut new: Report = serde_json::from_value(serde_json::to_value(&old).unwrap()).unwrap();
    new.packages.as_mut().unwrap().remove("removed");
    let diff = Comparison::between(&old, &new);
    let mut table = Table::new(&new, Some(&old), Some(&diff));
    assert_eq!(table.rows[table.visible[0]].cells[0], "large");
    assert!(table.rows[table.visible[0]].largest);
    table.column = 0;
    table.descending = true;
    table.refresh();
    assert_eq!(table.rows[table.visible[0]].cells[0], "small");
    table.query = "LIBFOO".into();
    table.refresh();
    assert_eq!(table.visible.len(), 1);
    assert_eq!(table.rows[table.visible[0]].cells[0], "large");
    table.query.clear();
    table.changes_only = true;
    table.refresh();
    assert_eq!(table.visible.len(), 1);
    assert_eq!(table.rows[table.visible[0]].change, Some(Change::Removed));
    assert!(!table.rows[table.visible[0]].largest);
}
