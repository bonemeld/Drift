//! The values a plugin is set up with: those an installed one declares, those a registry asks for before installing one,
//! and those a bundle's servers name. All are edited as one kind of form.

use std::rc::Rc;

use drift_engine::config::registry::{ConfigField, ConfigFieldKind, RegistryPlugin};
use drift_engine::hook::settings::{Choice, Setting, SettingKind};
use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _,
};
use serde_json::{Map, Value};

use crate::app::Shell;
use crate::design::{color, px, text_px};
use crate::i18n::t;
use crate::settings::fields::{self, Look};
use crate::settings::panel;
use crate::settings::rows::{self, Dropdown};

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Text {
        placeholder: String,
        secret: bool,
    },
    /// Several lines, read as JSON when `json`.
    Area {
        json: bool,
    },
    Number,
    Toggle,
    Choice(Vec<Choice>),
    Items {
        placeholder: String,
        secret: bool,
    },
    Pairs {
        labels: (String, String),
        secrets: (bool, bool),
    },
}

/// One box, or a pair of them, with a number it is kept by.
#[derive(Clone, Debug, Default, PartialEq)]
struct Row {
    id: u64,
    key: String,
    value: String,
    /// Its secret is in the clear.
    shown: bool,
}

#[derive(Clone, Debug)]
struct Field {
    key: String,
    label: String,
    description: String,
    kind: Kind,
    on: bool,
    rows: Vec<Row>,
}

pub struct Form {
    /// What it sets up, which its boxes are kept by.
    pub name: String,
    fields: Vec<Field>,
    /// The config it started from; what the form does not name is saved as it was.
    stored: Map<String, Value>,
    numbered: u64,
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn items(value: &Value) -> Vec<(String, String)> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(|item| (String::new(), text(item))).collect()
}

/// A declared setting's kind, and what it holds when nothing is stored.
fn declared(kind: &SettingKind) -> (Kind, Value) {
    match kind.clone() {
        SettingKind::Text {
            default,
            multiline: true,
            ..
        } => (Kind::Area { json: false }, default.into()),
        SettingKind::Text {
            default,
            placeholder,
            secret,
            ..
        } => (Kind::Text { placeholder, secret }, default.into()),
        SettingKind::Number { default, .. } => (Kind::Number, default.map_or(Value::Null, number)),
        SettingKind::Toggle { default } => (Kind::Toggle, default.into()),
        SettingKind::Choice { default, choices } => (Kind::Choice(choices), default.into()),
        SettingKind::Items {
            default,
            placeholder,
            secret,
        } => (Kind::Items { placeholder, secret }, default.into()),
        SettingKind::Pairs {
            default,
            key_label,
            value_label,
            secret_keys,
            secret_values,
        } => {
            let default = default.into_iter().map(|pair| (pair.key, Value::String(pair.value)));
            let kind = Kind::Pairs {
                labels: (key_label, value_label),
                secrets: (secret_keys, secret_values),
            };
            (kind, Value::Object(default.collect()))
        }
    }
}

/// A whole number stays one, so 5 is not saved as 5.0.
fn number(value: f64) -> Value {
    if value.fract() == 0. && value.abs() < 9e15 {
        return Value::from(value as i64);
    }
    Value::from(value)
}

impl Field {
    /// Its value to save; none leaves it unset.
    fn value(&self) -> Result<Option<Value>, String> {
        let first = self.rows.first().map(|row| row.value.as_str()).unwrap_or_default();
        Ok(Some(match &self.kind {
            Kind::Toggle => self.on.into(),
            Kind::Text { .. } | Kind::Choice(_) | Kind::Area { json: false } => first.into(),
            Kind::Number if first.trim().is_empty() => return Ok(None),
            // Text that is no number goes as it is, so the engine names the setting it does not fit.
            Kind::Number => first.trim().parse::<f64>().map_or_else(|_| first.into(), number),
            Kind::Area { json: true } if first.trim().is_empty() => return Ok(None),
            Kind::Area { json: true } => {
                serde_json::from_str(first).map_err(|error| format!("{}: {error}", self.label))?
            }
            Kind::Items { .. } => {
                let lines = self.rows.iter().filter(|row| !row.value.trim().is_empty());
                lines.map(|row| Value::from(row.value.as_str())).collect()
            }
            Kind::Pairs { .. } => {
                let named = self.rows.iter().filter(|row| !row.key.trim().is_empty());
                let pairs = named.map(|row| (row.key.clone(), Value::from(row.value.as_str())));
                Value::Object(pairs.collect())
            }
        }))
    }
}

impl Form {
    fn empty(name: &str, stored: &Value) -> Self {
        Self {
            name: name.to_string(),
            fields: Vec::new(),
            stored: stored.as_object().cloned().unwrap_or_default(),
            numbered: 0,
        }
    }

    fn add(&mut self, (key, label, description): (&str, &str, &str), kind: Kind, default: Value) {
        let value = self.stored.get(key).cloned().unwrap_or(default);
        let rows = match &kind {
            Kind::Items { .. } => items(&value),
            Kind::Pairs { .. } => {
                let pairs = value.as_object().into_iter().flatten();
                pairs.map(|(key, value)| (key.clone(), text(value))).collect()
            }
            Kind::Area { json: true } if !value.is_null() => {
                vec![(String::new(), serde_json::to_string_pretty(&value).unwrap_or_default())]
            }
            _ => vec![(String::new(), text(&value))],
        };
        let rows = rows.into_iter().map(|(key, value)| self.row(key, value)).collect();
        self.fields.push(Field {
            key: key.into(),
            label: label.into(),
            description: description.into(),
            on: value.as_bool().unwrap_or_default(),
            kind,
            rows,
        });
    }

    fn row(&mut self, key: String, value: String) -> Row {
        self.numbered += 1;
        Row {
            id: self.numbered,
            key,
            value,
            shown: false,
        }
    }

    /// An installed plugin's own settings.
    pub fn declared(name: &str, settings: &[Setting], stored: &Value) -> Self {
        let mut form = Self::empty(name, stored);
        for setting in settings {
            let (kind, default) = declared(&setting.kind);
            form.add((&setting.key, &setting.label, &setting.description), kind, default);
        }
        form
    }

    /// What an entry asks before it is installed: a component's config, or the values a bundle's servers name.
    pub fn asked(plugin: &RegistryPlugin) -> Self {
        let mut form = Self::empty(&plugin.id, &Value::Null);
        for field in &plugin.config {
            let about = field.description.as_deref().unwrap_or_default();
            form.add(
                (&field.key, &field.label, about),
                asked_kind(field),
                field.default.clone(),
            );
        }
        let servers = plugin.contents.iter().flat_map(|contents| &contents.servers);
        let mut names: Vec<&String> = servers.flat_map(|server| &server.asks).collect();
        names.sort();
        names.dedup();
        for name in names {
            let kind = Kind::Text {
                placeholder: String::new(),
                secret: true,
            };
            form.add((name, name, ""), kind, Value::Null);
        }
        form
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// The config to save, or what is wrong with it.
    pub fn config(&self) -> Result<Map<String, Value>, String> {
        let mut config = self.stored.clone();
        for field in &self.fields {
            match field.value()? {
                Some(value) => config.insert(field.key.clone(), value),
                None => config.remove(&field.key),
            };
        }
        Ok(config)
    }

    fn row_mut(&mut self, id: u64) -> Option<&mut Row> {
        self.fields
            .iter_mut()
            .flat_map(|field| &mut field.rows)
            .find(|row| row.id == id)
    }
}

fn asked_kind(field: &ConfigField) -> Kind {
    match field.kind {
        ConfigFieldKind::String => Kind::Text {
            placeholder: String::new(),
            secret: false,
        },
        ConfigFieldKind::List => Kind::Items {
            placeholder: String::new(),
            secret: false,
        },
        ConfigFieldKind::Boolean => Kind::Toggle,
        ConfigFieldKind::Number => Kind::Number,
        ConfigFieldKind::Json => Kind::Area { json: true },
    }
}

impl Shell {
    fn edit_plugin_form(&mut self, edit: impl FnOnce(&mut Form), cx: &mut Context<Self>) {
        if let Some(form) = self.settings().and_then(|settings| settings.plugins.form.as_mut()) {
            edit(form);
        }
        cx.notify();
    }

    fn edit_plugin_row(&mut self, id: u64, edit: impl FnOnce(&mut Row), cx: &mut Context<Self>) {
        self.edit_plugin_form(
            |form| {
                if let Some(row) = form.row_mut(id) {
                    edit(row);
                }
            },
            cx,
        );
    }
}

/// What typing in a box changes.
type Set = fn(&mut Row, String);

pub fn render(form: &Form, window: &mut Window, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let fields = form.fields.iter().enumerate();
    fields.map(|(at, field)| draw(form, (at, field), window, cx)).collect()
}

fn draw(form: &Form, (at, field): (usize, &Field), window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    if field.kind == Kind::Toggle {
        return rows::switch(
            &format!("plugin-{}-{}", form.name, field.key),
            (field.label.clone().into(), field.description.clone().into()),
            Some(field.on),
            Rc::new(move |shell, cx| {
                shell.edit_plugin_form(|form| form.fields[at].on = !form.fields[at].on, cx);
            }),
            cx,
        );
    }
    let boxes = match &field.kind {
        Kind::Choice(choices) => vec![choice(form, field, choices, cx)],
        Kind::Area { .. } => field.rows.iter().map(|row| area(form, row, window, cx)).collect(),
        Kind::Items { .. } | Kind::Pairs { .. } => list(form, (at, field), window, cx),
        _ => field
            .rows
            .iter()
            .map(|row| line(form, field, row, window, cx))
            .collect(),
    };
    let label = div()
        .text_size(text_px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .child(field.label.clone());
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(label)
        .when(!field.description.is_empty(), |shown| {
            shown.child(small(field.description.clone()))
        })
        .children(boxes)
        .into_any_element()
}

fn small(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_size(text_px(11.5))
        .text_color(color::ink_faint())
        .child(text.into())
        .into_any_element()
}

fn choice(form: &Form, field: &Field, choices: &[Choice], cx: &mut Context<Shell>) -> AnyElement {
    let Some(row) = field.rows.first() else {
        return div().into_any_element();
    };
    let id = row.id;
    let options = choices
        .iter()
        .map(|choice| (choice.value.clone().into(), choice.label.clone().into()))
        .collect();
    let picked = rows::dropdown(
        &format!("plugin-{}-{id}", form.name),
        Dropdown::one(options, row.value.clone()),
        Rc::new(move |shell, key, cx| shell.edit_plugin_row(id, |row| row.value = key.to_string(), cx)),
        cx,
    );
    div().flex().child(picked).into_any_element()
}

fn area(form: &Form, row: &Row, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let id = row.id;
    let save: fields::Save = Rc::new(move |shell, text, cx| shell.edit_plugin_row(id, |row| row.value = text, cx));
    fields::area(
        format!("plugin-{}-{id}", form.name),
        (&row.value, "", (4, 10)),
        save,
        window,
        cx,
    )
}

/// A box for one side of `row`, masked while its secret is hidden.
fn typed(
    id: String,
    (row, given): (&Row, &str),
    (set, look): (Set, Look),
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let at = row.id;
    let look = Look {
        code: true,
        live: true,
        masked: look.masked && !row.shown,
        ..look
    };
    let save: fields::Save = Rc::new(move |shell, text, cx| shell.edit_plugin_row(at, |row| set(row, text), cx));
    // A box keeps the mask it was made with, so showing the value makes another.
    fields::saved(format!("{id}-{}", look.masked), (given, look), save, window, cx)
}

fn hints(kind: &Kind) -> ((String, String), (bool, bool)) {
    match kind {
        Kind::Text { placeholder, secret } | Kind::Items { placeholder, secret } => {
            ((String::new(), placeholder.clone()), (false, *secret))
        }
        Kind::Pairs { labels, secrets } => (labels.clone(), *secrets),
        _ => Default::default(),
    }
}

/// A row's box, or its two for a pair, with an eye when either is a secret.
fn line(form: &Form, field: &Field, row: &Row, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let ((key_hint, value_hint), (key_secret, value_secret)) = hints(&field.kind);
    let (id, base) = (row.id, format!("plugin-{}-{}", form.name, row.id));
    let look = |placeholder: String, masked: bool| Look {
        placeholder: placeholder.into(),
        masked,
        ..Look::default()
    };
    let mut parts = Vec::new();
    if matches!(field.kind, Kind::Pairs { .. }) {
        let set: Set = |row, text| row.key = text;
        let look = look(key_hint, key_secret);
        parts.push(typed(format!("{base}-key"), (row, &row.key), (set, look), window, cx));
    }
    let set: Set = |row, text| row.value = text;
    let look = look(value_hint, value_secret);
    parts.push(typed(
        format!("{base}-value"),
        (row, &row.value),
        (set, look),
        window,
        cx,
    ));
    if key_secret || value_secret {
        let (icon, says) = match row.shown {
            true => ("icons/eye-off.svg", "drift.plugins.settings.hide"),
            false => ("icons/eye.svg", "drift.plugins.settings.show"),
        };
        let eye = panel::icon_button(format!("{base}-eye"), icon, t(says))
            .on_click(cx.listener(move |shell, _, _, cx| shell.edit_plugin_row(id, |row| row.shown = !row.shown, cx)));
        parts.push(eye.into_any_element());
    }
    if matches!(field.kind, Kind::Items { .. } | Kind::Pairs { .. }) {
        let remove = panel::icon_button(
            format!("{base}-remove"),
            "icons/x.svg",
            t("drift.plugins.settings.remove"),
        );
        let remove = remove.on_click(cx.listener(move |shell, _, _, cx| {
            shell.edit_plugin_form(
                |form| {
                    form.fields
                        .iter_mut()
                        .for_each(|field| field.rows.retain(|row| row.id != id))
                },
                cx,
            );
        }));
        parts.push(remove.into_any_element());
    }
    fields::line(parts)
}

fn list(form: &Form, (at, field): (usize, &Field), window: &mut Window, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let mut lines: Vec<AnyElement> = field
        .rows
        .iter()
        .map(|row| line(form, field, row, window, cx))
        .collect();
    let add = rows::button(
        format!("plugin-{}-{}-add", form.name, field.key),
        t("drift.plugins.settings.add"),
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.edit_plugin_form(
            |form| {
                let row = form.row(String::new(), String::new());
                form.fields[at].rows.push(row);
            },
            cx,
        );
    }));
    lines.push(fields::line([add.into_any_element()]));
    lines
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn settings() -> Vec<Setting> {
        serde_json::from_value(json!([
            { "key": "host", "label": "Host", "kind":
                { "type": "text", "default": "localhost", "placeholder": "", "multiline": false, "secret": false } },
            { "key": "limit", "label": "Limit", "kind":
                { "type": "number", "default": 5.0, "min": null, "max": null, "integer": true } },
            { "key": "strict", "label": "Strict", "kind": { "type": "toggle", "default": true } },
            { "key": "paths", "label": "Paths", "kind":
                { "type": "items", "default": ["src"], "placeholder": "", "secret": false } },
            { "key": "names", "label": "Names", "kind": { "type": "pairs", "default": [{ "key": "a", "value": "b" }],
                "keyLabel": "Name", "valueLabel": "Value", "secretKeys": false, "secretValues": true } },
        ]))
        .expect("settings")
    }

    #[test]
    fn an_unchanged_form_saves_its_defaults_and_keeps_what_it_does_not_name() {
        let form = Form::declared("guard", &settings(), &json!({ "extra": 1, "limit": 9 }));
        let expected = json!({
            "extra": 1, "host": "localhost", "limit": 9, "strict": true, "paths": ["src"], "names": { "a": "b" },
        });
        assert_eq!(Value::Object(form.config().unwrap()), expected);
    }

    #[test]
    fn empty_rows_are_left_out_and_an_emptied_number_is_unset() {
        let mut form = Form::declared("guard", &settings(), &json!({ "limit": 9 }));
        for field in &mut form.fields {
            for row in &mut field.rows {
                row.key.clear();
                row.value.clear();
            }
        }
        let expected = json!({ "host": "", "strict": true, "paths": [], "names": {} });
        assert_eq!(Value::Object(form.config().unwrap()), expected);
    }

    #[test]
    fn a_registry_entry_asks_for_its_config_and_its_servers_values_once_each() {
        let plugin: RegistryPlugin = serde_json::from_value(json!({
            "id": "tools", "name": "Tools",
            "config": [{ "key": "map", "label": "Map", "type": "json", "default": { "rs": ["rustfmt"] } }],
            "contents": { "servers": [{ "name": "a", "asks": ["TOKEN", "HOST"] }, { "name": "b", "asks": ["TOKEN"] }] },
        }))
        .unwrap();
        let mut form = Form::asked(&plugin);
        let keys: Vec<&str> = form.fields.iter().map(|field| field.key.as_str()).collect();
        assert_eq!(keys, ["map", "HOST", "TOKEN"]);
        assert_eq!(form.config().unwrap()["map"], json!({ "rs": ["rustfmt"] }));
        form.fields[0].rows[0].value = "{".into();
        assert!(form.config().unwrap_err().starts_with("Map: "));
    }
}
