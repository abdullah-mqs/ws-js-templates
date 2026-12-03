//! WS-JS: slint-interpreter ko wasm32 par chalata hai, aur JS ke liye generic bridge deta hai.
//! Ye wahi methods hain jo Go bridge (slint-go) mein hain. Errors JS exception ban te hain.
//! Values tagged JSON mein aati hain: {"t": "int", "v": 3}.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;

use serde_json::{Map, Value as Json, json};
use slint::{Brush, Color, ComponentHandle, LogicalSize, Model, ModelRc, SharedString, VecModel};
use slint_interpreter::{ComponentInstance, Compiler, Struct, Value};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(s: &str);
}

struct Loaded {
    name: String,
    instance: Rc<ComponentInstance>,
    /// List properties ke VecModel handles (model_* functions ke liye).
    models: HashMap<String, Rc<VecModel<Value>>>,
}

// wasm single-threaded hai, is liye thread_local kaafi hai.
thread_local! {
    static LOADED: RefCell<Option<Loaded>> = const { RefCell::new(None) };
}

const NOT_LOADED: &str = "pehle load_slint call karo";

fn js_err(msg: impl ToString) -> JsValue {
    JsValue::from_str(&msg.to_string())
}

/// Panic ka message browser console mein dikhane ke liye. Sab se pehle call karo.
#[wasm_bindgen]
pub fn init_panic_hook() {
    console_error_panic_hook::set_once();
}

/// Source compile karta hai. files_json mein wo saari imported .slint files hain jo JS ne fetch ki hain.
#[wasm_bindgen]
pub async fn load_slint(source: String, path: String, files_json: String) -> Result<String, JsValue> {
    let files: HashMap<String, String> = serde_json::from_str(&files_json).map_err(js_err)?;
    let files: HashMap<String, String> = files
        .into_iter()
        .map(|(k, v)| (normalize(&k), v))
        .collect();

    let mut compiler = Compiler::default();
    compiler.set_edition((1, 19));
    compiler.set_style("cosmic".into());
    compiler.set_file_loader(move |import: &Path| -> Pin<Box<dyn Future<Output = Option<std::io::Result<String>>>>> {
        let found = lookup(&files, import);
        Box::pin(async move { found.map(Ok::<String, std::io::Error>) })
    });

    let compiled = compiler.build_from_source(source, PathBuf::from(path)).await;
    if compiled.has_errors() {
        let msgs: Vec<String> = compiled.diagnostics().map(|d| d.to_string()).collect();
        return Err(js_err(msgs.join("\n")));
    }
    let name: String = compiled
        .component_names()
        .next()
        .map(|n| n.to_string())
        .ok_or_else(|| js_err("slint mein koi exported component nahi"))?;
    let definition = compiled
        .component(&name)
        .ok_or_else(|| js_err("component load nahi hua"))?;
    let instance = definition.create().map_err(js_err)?;
    LOADED.with(|l| {
        *l.borrow_mut() = Some(Loaded {
            name: name.clone(),
            instance: Rc::new(instance),
            models: HashMap::new(),
        })
    });
    Ok(name)
}

/// Slint ke import path ko file map ki key se match karne layak banata hai (./ aur ../ hata kar).
fn normalize(p: &str) -> String {
    let unified = p.replace('\\', "/");
    let mut out: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out.join("/")
}

/// Import path ko JS ki files mein dhoondta hai. Na mile to None, taake Slint ka built-in resolution chale (std-widgets ke liye).
fn lookup(files: &HashMap<String, String>, import: &Path) -> Option<String> {
    let want = normalize(&import.to_string_lossy());
    if let Some(src) = files.get(&want) {
        return Some(src.clone());
    }
    files
        .iter()
        .find(|(key, _)| want.ends_with(&format!("/{key}")))
        .map(|(_, src)| src.clone())
}

/// UI dikhata hai. Browser mein run() exception throw karta hai, jo normal hai, is liye ignore karte hain.
#[wasm_bindgen]
pub fn run_ui() -> Result<(), JsValue> {
    let inst = root_instance(None)?;
    let _ = inst.run();
    Ok(())
}

/// Event loop band karta hai.
#[wasm_bindgen]
pub fn quit_ui() -> Result<(), JsValue> {
    slint::quit_event_loop().map_err(js_err)
}

/// Root instance ka clone. Borrow pehle chhod diya jata hai, taake callbacks ke andar bridge dobara call ho sake.
fn root_instance(component: Option<&str>) -> Result<Rc<ComponentInstance>, JsValue> {
    LOADED.with(|l| {
        let l = l.borrow();
        let loaded = l.as_ref().ok_or_else(|| js_err(NOT_LOADED))?;
        if let Some(c) = component {
            if loaded.name != c {
                return Err(js_err(format!(
                    "component '{c}' nahi, root '{}' hai",
                    loaded.name
                )));
            }
        }
        Ok(loaded.instance.clone())
    })
}

// ---------------------------------------------------------------------------
// Window
// ---------------------------------------------------------------------------

/// Window ka title (Slint ki builtin Window property).
#[wasm_bindgen]
pub fn window_set_title(title: &str) -> Result<(), JsValue> {
    let inst = root_instance(None)?;
    inst.set_property("title", Value::String(SharedString::from(title)))
        .map_err(js_err)
}

/// Window ka logical size.
#[wasm_bindgen]
pub fn window_set_size(width: f32, height: f32) -> Result<(), JsValue> {
    if !(width > 0.0 && height > 0.0) {
        return Err(js_err("width aur height 0 se bade hone chahiye"));
    }
    let inst = root_instance(None)?;
    inst.window().set_size(LogicalSize::new(width, height));
    Ok(())
}

// ---------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------

/// Root component ki property set karta hai. `tagged` = {"t": "...", "v": ...}.
#[wasm_bindgen]
pub fn set_property(component: &str, name: &str, tagged: &str) -> Result<(), JsValue> {
    let inst = root_instance(Some(component))?;
    let (tag, body) = parse_tagged(tagged)?;
    match tag.as_str() {
        "array" => {
            let rc = Rc::new(VecModel::from(json_items(&body)?));
            inst.set_property(name, Value::Model(ModelRc::from(rc.clone())))
                .map_err(js_err)?;
            register_model(name, rc)
        }
        "enum" => {
            let current = inst.get_property(name).map_err(js_err)?;
            let value = enum_value(current, &body)?;
            inst.set_property(name, value).map_err(js_err)
        }
        _ => {
            let value = to_value(&tag, &body)?;
            inst.set_property(name, value).map_err(js_err)
        }
    }
}

/// Root component ki property parhta hai, tagged JSON string deta hai.
#[wasm_bindgen]
pub fn get_property(component: &str, name: &str) -> Result<String, JsValue> {
    let inst = root_instance(Some(component))?;
    let value = inst.get_property(name).map_err(js_err)?;
    tagged_json(&value).map_err(js_err)
}

/// Global property set karta hai. Naam "Global.property" format mein hota hai.
#[wasm_bindgen]
pub fn set_global_property(name: &str, tagged: &str) -> Result<(), JsValue> {
    let (global, prop) = split_global(name)?;
    let inst = root_instance(None)?;
    let (tag, body) = parse_tagged(tagged)?;
    let value = if tag == "enum" {
        let current = inst.get_global_property(global, prop).map_err(js_err)?;
        enum_value(current, &body)?
    } else {
        to_value(&tag, &body)?
    };
    inst.set_global_property(global, prop, value).map_err(js_err)
}

/// Global property parhta hai, tagged JSON string deta hai.
#[wasm_bindgen]
pub fn get_global_property(name: &str) -> Result<String, JsValue> {
    let (global, prop) = split_global(name)?;
    let inst = root_instance(None)?;
    let value = inst.get_global_property(global, prop).map_err(js_err)?;
    tagged_json(&value).map_err(js_err)
}

fn split_global(path: &str) -> Result<(&str, &str), JsValue> {
    path.split_once('.').ok_or_else(|| {
        js_err(format!(
            "global ka naam 'Global.property' format mein do, mila: {path}"
        ))
    })
}

/// Enum ki naya variant value banata hai. Enum ka naam current value se uthaya jata hai.
fn enum_value(current: Value, body: &Json) -> Result<Value, JsValue> {
    let variant = body
        .as_str()
        .ok_or_else(|| js_err("enum ke liye string chahiye"))?;
    match current {
        Value::EnumerationValue(enum_name, _) => {
            Ok(Value::EnumerationValue(enum_name, variant.to_string()))
        }
        _ => Err(js_err("ye property enum type ki nahi hai")),
    }
}

// ---------------------------------------------------------------------------
// Callbacks and functions
// ---------------------------------------------------------------------------

/// Slint callback register karta hai. Fire hone par JS handler ko args ka plain JSON array string milta hai.
#[wasm_bindgen]
pub fn on_callback(component: &str, name: &str, handler: js_sys::Function) -> Result<(), JsValue> {
    let inst = root_instance(Some(component))?;
    inst.set_callback(name, move |args: &[Value]| -> Value {
        let items: Vec<Json> = args
            .iter()
            .map(|a| value_to_json(a).unwrap_or(Json::Null))
            .collect();
        let payload = JsValue::from_str(&Json::Array(items).to_string());
        if let Err(e) = handler.call1(&JsValue::NULL, &payload) {
            console_error(&format!("callback handler error: {e:?}"));
        }
        Value::Void
    })
    .map_err(js_err)
}

/// Slint function call karta hai. args = tagged values ka JSON array. Result tagged JSON string.
#[wasm_bindgen]
pub fn invoke_method(component: &str, name: &str, args_json: &str) -> Result<String, JsValue> {
    let inst = root_instance(Some(component))?;
    let args = tagged_args(args_json)?;
    let result = inst.invoke(name, &args).map_err(js_err)?;
    tagged_json(&result).map_err(js_err)
}

/// Root component ke callable ko ek tagged argument ke saath trigger karta hai.
#[wasm_bindgen]
pub fn emit_event(event: &str, tagged: &str) -> Result<(), JsValue> {
    let inst = root_instance(None)?;
    let (tag, body) = parse_tagged(tagged)?;
    let arg = to_value(&tag, &body)?;
    inst.invoke(event, &[arg]).map(|_| ()).map_err(js_err)
}

fn tagged_args(args_json: &str) -> Result<Vec<Value>, JsValue> {
    let raw: Vec<Json> = serde_json::from_str(args_json).map_err(js_err)?;
    raw.into_iter()
        .map(|item| {
            let (tag, body) = split_tag(item)?;
            to_value(&tag, &body)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Models (lists)
// ---------------------------------------------------------------------------

/// List ke end mein item daalta hai.
#[wasm_bindgen]
pub fn model_push(model: &str, tagged: &str) -> Result<(), JsValue> {
    let (tag, body) = parse_tagged(tagged)?;
    let item = to_value(&tag, &body)?;
    model_handle(model)?.push(item);
    Ok(())
}

/// Index par ka item hatata hai.
#[wasm_bindgen]
pub fn model_remove(model: &str, index: i32) -> Result<(), JsValue> {
    let m = model_handle(model)?;
    let row = check_index(index, m.row_count())?;
    let _ = m.remove(row);
    Ok(())
}

/// Index par ka item badalta hai.
#[wasm_bindgen]
pub fn model_set(model: &str, index: i32, tagged: &str) -> Result<(), JsValue> {
    let (tag, body) = parse_tagged(tagged)?;
    let item = to_value(&tag, &body)?;
    let m = model_handle(model)?;
    let row = check_index(index, m.row_count())?;
    m.set_row_data(row, item);
    Ok(())
}

/// Index par ka item tagged JSON string mein deta hai.
#[wasm_bindgen]
pub fn model_get(model: &str, index: i32) -> Result<String, JsValue> {
    let m = model_handle(model)?;
    let row = check_index(index, m.row_count())?;
    let item = m.row_data(row).ok_or_else(|| js_err("row ka data nahi mila"))?;
    tagged_json(&item).map_err(js_err)
}

/// Poori list khali karta hai.
#[wasm_bindgen]
pub fn model_clear(model: &str) -> Result<(), JsValue> {
    model_handle(model)?.clear();
    Ok(())
}

/// List ki length deta hai.
#[wasm_bindgen]
pub fn model_len(model: &str) -> Result<i32, JsValue> {
    let len = model_handle(model)?.row_count();
    i32::try_from(len).map_err(|_| js_err("list bahut badi hai"))
}

/// List property ka VecModel handle. Pehli baar ho to current list ko VecModel mein copy karke register karta hai.
fn model_handle(name: &str) -> Result<Rc<VecModel<Value>>, JsValue> {
    let (inst, cached) = LOADED.with(|l| -> Result<_, JsValue> {
        let l = l.borrow();
        let loaded = l.as_ref().ok_or_else(|| js_err(NOT_LOADED))?;
        Ok((loaded.instance.clone(), loaded.models.get(name).cloned()))
    })?;
    if let Some(rc) = cached {
        return Ok(rc);
    }
    let items: Vec<Value> = match inst.get_property(name).map_err(js_err)? {
        Value::Model(m) => (0..m.row_count()).filter_map(|i| m.row_data(i)).collect(),
        Value::Void => Vec::new(),
        _ => return Err(js_err(format!("'{name}' list property nahi hai"))),
    };
    let rc = Rc::new(VecModel::from(items));
    inst.set_property(name, Value::Model(ModelRc::from(rc.clone())))
        .map_err(js_err)?;
    register_model(name, rc.clone())?;
    Ok(rc)
}

fn register_model(name: &str, rc: Rc<VecModel<Value>>) -> Result<(), JsValue> {
    LOADED.with(|l| {
        let mut l = l.borrow_mut();
        let loaded = l.as_mut().ok_or_else(|| js_err(NOT_LOADED))?;
        loaded.models.insert(name.to_string(), rc);
        Ok(())
    })
}

fn check_index(index: i32, len: usize) -> Result<usize, JsValue> {
    usize::try_from(index)
        .ok()
        .filter(|&i| i < len)
        .ok_or_else(|| js_err(format!("index {index} range se bahar hai (length {len})")))
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

fn parse_tagged(input: &str) -> Result<(String, Json), JsValue> {
    let raw: Json = serde_json::from_str(input).map_err(js_err)?;
    split_tag(raw)
}

fn split_tag(raw: Json) -> Result<(String, Json), JsValue> {
    let Json::Object(mut obj) = raw else {
        return Err(js_err(r#"tagged object chahiye: {"t": "...", "v": ...}"#));
    };
    let tag = match obj.remove("t") {
        Some(Json::String(t)) => t,
        _ => return Err(js_err(r#"tagged object mein "t" string hona chahiye"#)),
    };
    Ok((tag, obj.remove("v").unwrap_or(Json::Null)))
}

fn to_value(tag: &str, body: &Json) -> Result<Value, JsValue> {
    let as_f64 = || {
        body.as_f64()
            .ok_or_else(|| js_err(format!("'{tag}' ke liye number chahiye")))
    };
    match tag {
        "string" => body
            .as_str()
            .map(|s| Value::String(SharedString::from(s)))
            .ok_or_else(|| js_err("'string' ke liye string chahiye")),
        "int" => {
            let n = as_f64()?;
            if n.fract() != 0.0 {
                return Err(js_err(format!("'int' whole number chahiye, mila {n}")));
            }
            Ok(Value::Number(n))
        }
        "float" | "length" | "angle" | "duration" => Ok(Value::Number(as_f64()?)),
        "bool" => body
            .as_bool()
            .map(Value::Bool)
            .ok_or_else(|| js_err("'bool' ke liye boolean chahiye")),
        "color" => {
            let s = body
                .as_str()
                .ok_or_else(|| js_err("'color' ke liye string chahiye"))?;
            let c = parse_color(s).map_err(js_err)?;
            Ok(Value::Brush(Brush::SolidColor(c)))
        }
        "void" => Ok(Value::Void),
        "struct" => {
            if !body.is_object() {
                return Err(js_err("'struct' ke liye JSON object chahiye"));
            }
            json_to_value(body).map_err(js_err)
        }
        "array" => Ok(Value::Model(ModelRc::new(VecModel::from(json_items(body)?)))),
        "enum" => Err(js_err("enum ke liye set_property ya set_global_property use karo")),
        other => Err(js_err(format!("unknown type tag '{other}'"))),
    }
}

fn json_items(j: &Json) -> Result<Vec<Value>, JsValue> {
    match j {
        Json::Array(items) => items
            .iter()
            .map(|i| json_to_value(i).map_err(js_err))
            .collect(),
        _ => Err(js_err("'array' ke liye JSON array chahiye")),
    }
}

/// Plain JSON ko shape ke hisaab se Slint Value banata hai (recursion se).
fn json_to_value(j: &Json) -> Result<Value, String> {
    Ok(match j {
        Json::Null => Value::Void,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => Value::Number(n.as_f64().ok_or("number convert nahi hua")?),
        Json::String(s) => Value::String(SharedString::from(s.as_str())),
        Json::Array(items) => {
            let values = items
                .iter()
                .map(json_to_value)
                .collect::<Result<Vec<_>, _>>()?;
            Value::Model(ModelRc::new(VecModel::from(values)))
        }
        Json::Object(map) => {
            let fields = map
                .iter()
                .map(|(k, v)| Ok::<_, String>((k.clone(), json_to_value(v)?)))
                .collect::<Result<Struct, String>>()?;
            Value::Struct(fields)
        }
    })
}

fn parse_color(s: &str) -> Result<Color, String> {
    let hex = s.strip_prefix('#').ok_or("color '#' se shuru hona chahiye")?;
    let n: Vec<u8> = hex
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<Vec<u8>>>()
        .ok_or("color mein invalid hex digit hai")?;
    let (r, g, b, a) = match n.as_slice() {
        [r, g, b] => (r * 17, g * 17, b * 17, 255),
        [r1, r2, g1, g2, b1, b2] => (r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, 255),
        [r1, r2, g1, g2, b1, b2, a1, a2] => {
            (r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, a1 * 16 + a2)
        }
        _ => return Err("color #rgb, #rrggbb ya #rrggbbaa hona chahiye".into()),
    };
    Ok(Color::from_argb_u8(a, r, g, b))
}

fn value_to_json(v: &Value) -> Result<Json, String> {
    Ok(match v {
        Value::Void => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Number(n) => serde_json::Number::from_f64(*n)
            .map(Json::Number)
            .unwrap_or(Json::Null),
        Value::String(s) => Json::String(s.to_string()),
        Value::Brush(Brush::SolidColor(c)) => Json::String(format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            c.red(),
            c.green(),
            c.blue(),
            c.alpha()
        )),
        Value::Model(m) => Json::Array(
            (0..m.row_count())
                .filter_map(|i| m.row_data(i))
                .map(|item| value_to_json(&item))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Value::Struct(s) => Json::Object(
            s.iter()
                .map(|(k, val)| Ok((k.to_string(), value_to_json(val)?)))
                .collect::<Result<Map<String, Json>, String>>()?,
        ),
        Value::EnumerationValue(_, variant) => Json::String(variant.clone()),
        _ => return Err("is type ki value JS ko nahi bheji ja sakti".into()),
    })
}

fn tagged_json(v: &Value) -> Result<String, String> {
    let tag = match v {
        Value::Void => "void",
        Value::Bool(_) => "bool",
        Value::Number(_) => "float",
        Value::String(_) => "string",
        Value::Brush(_) => "color",
        Value::Model(_) => "array",
        Value::Struct(_) => "struct",
        Value::EnumerationValue(..) => "enum",
        _ => "unsupported",
    };
    Ok(json!({ "t": tag, "v": value_to_json(v)? }).to_string())
}

