//! What a Wallpaper Engine scene shows: one picture, and how parts of it move.

use crate::package::{Kind, Package, Result, Texture};
use windows::core::{Interface, HSTRING};
use windows::Data::Json::{IJsonValue, JsonArray, JsonObject, JsonValueType};

pub struct Scene {
    pub picture: Texture,
    pub shake: Option<Shake>,
    pub flow: Option<Flow>,
}

/// Swings parts of the picture back and forth, like branches in the wind.
pub struct Shake {
    pub mask: Texture,
    pub speed: f32,
    pub strength: f32,
    pub bounds: [f32; 2],
    pub friction: [f32; 2],
}

/// Lets parts of the picture stream along, like water or fog.
pub struct Flow {
    pub mask: Texture,
    /// Small noise that keeps neighbouring places from starting over at the same moment.
    pub noise: Texture,
    pub speed: f32,
    pub strength: f32,
    pub feather: f32,
    pub noise_scale: f32,
}

impl Scene {
    pub fn read(package: &Package) -> Result<Self> {
        let scene = object(package.file("scene.json")?)?;
        let size = inner(&scene, "general").and_then(|general| inner(&general, "orthogonalprojection"));
        let size = size.map(|size| [number(&size, "width", 0.0), number(&size, "height", 0.0)]);
        let objects = scene.GetNamedArray(&"objects".into()).map_err(|_| "the scene is empty")?;
        let mut found = None;
        for item in list(&objects).filter(is_shown) {
            // The wallpaper stays silent.
            if array(&item, "sound").is_some() {
                continue;
            }
            if text(&item, "image").is_some() {
                if found.replace(item).is_some() {
                    return Err("it is made of several pictures".into());
                }
            } else {
                return Err("it has moving parts other than its picture".into());
            }
        }
        let item = found.ok_or("it has no picture")?;
        let (at, own) = (pair(&item, "origin", [0.0; 2]), pair(&item, "size", [0.0; 2]));
        if let Some(size) = size {
            let fills = (0..2).all(|i| (own[i] - size[i]).abs() < 2.0 && (at[i] - size[i] / 2.0).abs() < 2.0);
            fills.then_some(()).ok_or("its picture does not fill the scene")?;
        }
        let picture = package.texture(&picture_name(package, &text(&item, "image").unwrap_or_default())?)?;
        let mut scene = Self { picture, shake: None, flow: None };
        for effect in array(&item, "effects").iter().flat_map(list).filter(is_shown) {
            scene.add(package, &effect)?;
        }
        Ok(scene)
    }

    fn add(&mut self, package: &Package, effect: &JsonObject) -> Result<()> {
        let file = text(effect, "file").unwrap_or_default();
        let name = file.split('/').rev().nth(1).unwrap_or_default();
        let pass = array(effect, "passes").and_then(|passes| passes.GetObjectAt(0).ok()).ok_or("an effect is empty")?;
        let values = inner(&pass, "constantshadervalues").map_or_else(JsonObject::new, Ok).map_err(|_| "an effect cannot be read")?;
        let choices = inner(&pass, "combos").map_or_else(JsonObject::new, Ok).map_err(|_| "an effect cannot be read")?;
        let picture = |at| array(&pass, "textures").and_then(|all| all.GetStringAt(at).ok()).map(|name| name.to_string());
        let mask = || {
            let mask = package.texture(&picture(1).ok_or("an effect has no mask")?)?;
            (mask.kind == Kind::Pair).then_some(mask).ok_or_else(|| "an effect's mask is of an unknown kind".to_string())
        };
        let plain = ["NOISE", "DIRECTION", "AUDIOPROCESSING"].iter().all(|choice| number(&choices, choice, 0.0) == 0.0);
        match name {
            "shake" if self.shake.is_none() && self.flow.is_none() && plain && picture(2).is_none() && picture(3).is_none() => {
                self.shake = Some(Shake {
                    mask: mask()?,
                    speed: number(&values, "speed", 1.0),
                    strength: number(&values, "strength", 0.1),
                    bounds: pair(&values, "bounds", [0.0, 1.0]),
                    friction: pair(&values, "friction", [1.0, 1.0]),
                })
            }
            "waterflow" if self.flow.is_none() => {
                let noise = package.texture(&picture(2).unwrap_or("effects/waterflowphase".into()))?;
                (noise.kind == Kind::Rgba).then_some(()).ok_or("the flow's noise is of an unknown kind")?;
                self.flow = Some(Flow {
                    mask: mask()?,
                    noise,
                    speed: number(&values, "speed", 1.0),
                    strength: number(&values, "strength", 1.0),
                    feather: number(&values, "feather", 0.4),
                    noise_scale: number(&values, "phasescale", 2.0),
                })
            }
            _ => return Err(format!("it uses the effect \"{name}\" in a way that is not supported")),
        }
        Ok(())
    }
}

/// Follows a scene's model to its material, and that to its picture.
fn picture_name(package: &Package, model: &str) -> Result<String> {
    let material = text(&object(package.file(model)?)?, "material").ok_or("the picture has no material")?;
    let passes = array(&object(package.file(&material)?)?, "passes").ok_or("the material is empty")?;
    let names = passes.GetObjectAt(0).ok().and_then(|pass| array(&pass, "textures"));
    names.and_then(|names| names.GetStringAt(0).ok()).map(|name| name.to_string()).ok_or("the material has no picture".into())
}

fn object(file: &[u8]) -> Result<JsonObject> {
    JsonObject::Parse(&HSTRING::from(String::from_utf8_lossy(file).as_ref())).map_err(|_| "the scene cannot be read".into())
}

/// A value, or what stands in its place when the wallpaper lets people adjust it.
fn value(of: &JsonObject, name: &str) -> Option<IJsonValue> {
    let found = of.GetNamedValue(&name.into()).ok()?;
    let adjustable = found.GetObject().ok().and_then(|inner| inner.GetNamedValue(&"value".into()).ok());
    adjustable.map_or_else(|| found.cast().ok(), |inner| inner.cast().ok())
}

fn inner(of: &JsonObject, name: &str) -> Option<JsonObject> {
    of.GetNamedObject(&name.into()).ok()
}

fn array(of: &JsonObject, name: &str) -> Option<JsonArray> {
    of.GetNamedArray(&name.into()).ok()
}

fn list(array: &JsonArray) -> impl Iterator<Item = JsonObject> {
    let array = array.clone();
    (0..array.Size().unwrap_or(0)).filter_map(move |at| array.GetObjectAt(at).ok())
}

fn is_shown(item: &JsonObject) -> bool {
    value(item, "visible").and_then(|shown| shown.GetBoolean().ok()).unwrap_or(true)
}

fn text(of: &JsonObject, name: &str) -> Option<String> {
    Some(value(of, name)?.GetString().ok()?.to_string())
}

fn numbers(of: &JsonObject, name: &str) -> Vec<f32> {
    let Some(value) = value(of, name) else { return Vec::new() };
    match value.ValueType() {
        Ok(JsonValueType::Number) => value.GetNumber().into_iter().map(|n| n as f32).collect(),
        Ok(JsonValueType::String) => {
            let text = value.GetString().unwrap_or_default().to_string();
            text.split_whitespace().filter_map(|n| n.parse().ok()).filter(|n: &f32| n.is_finite()).collect()
        }
        _ => Vec::new(),
    }
}

fn number(of: &JsonObject, name: &str, otherwise: f32) -> f32 {
    numbers(of, name).first().copied().unwrap_or(otherwise)
}

fn pair(of: &JsonObject, name: &str, otherwise: [f32; 2]) -> [f32; 2] {
    match numbers(of, name)[..] {
        [a, b, ..] => [a, b],
        [a] => [a, a],
        [] => otherwise,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn tex(format: u32, width: u32, height: u32, bytes: &[u8]) -> Vec<u8> {
        let numbers = |list: &[u32]| list.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
        let head = [b"TEXV0005\0TEXI0001\0".to_vec(), numbers(&[format, 0, width, height, width, height, 0]), b"TEXB0003\0".to_vec()].concat();
        [head, numbers(&[1, u32::MAX, 1, width, height, 0, 0, bytes.len() as u32]), bytes.to_vec()].concat()
    }

    fn pack(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = [&8u32.to_le_bytes(), b"PKGV0023".as_slice(), &(files.len() as u32).to_le_bytes()].concat();
        let mut at = 0;
        for (name, content) in files {
            out.extend([&(name.len() as u32).to_le_bytes(), name.as_bytes(), &(at as u32).to_le_bytes(), &(content.len() as u32).to_le_bytes()].concat());
            at += content.len();
        }
        files.iter().for_each(|(_, content)| out.extend(content));
        out
    }

    fn scene(objects: &str) -> Vec<u8> {
        format!(r#"{{"general": {{"orthogonalprojection": {{"width": 256, "height": 144}}}}, "objects": [{objects}]}}"#).into_bytes()
    }

    const EFFECTS: &str = r#"[
        {"file": "effects/shake/effect.json", "passes": [{"constantshadervalues": {"speed": 0.74, "strength": {"user": "power", "value": 0.2}}, "textures": [null, "shake"]}]},
        {"file": "effects/waterflow/effect.json", "passes": [{"constantshadervalues": {"speed": 0.21, "strength": 0.3}, "textures": [null, "flow", "noise"]}]}]"#;

    fn with(objects: &str, strongest: u8) -> Vec<u8> {
        let (width, height) = (256u32, 144u32);
        let picture: Vec<u8> = (0..width * height).flat_map(|i| [(i % width) as u8, (i / width) as u8, (i * 7 % 251) as u8, 255]).collect();
        let middle = |i: u32| (96..160).contains(&(i % width)) && (54..90).contains(&(i / width));
        let mask: Vec<u8> = (0..width * height).flat_map(|i| [127, 127 + if middle(i) { strongest } else { 0 }]).collect();
        pack(&[
            ("scene.json", scene(objects)),
            ("models/a.json", br#"{"material": "materials/a.json"}"#.to_vec()),
            ("materials/a.json", br#"{"passes": [{"textures": ["a"]}]}"#.to_vec()),
            ("materials/a.tex", tex(0, width, height, &picture)),
            ("materials/shake.tex", tex(8, width, height, &mask)),
            ("materials/flow.tex", tex(8, width, height, &mask)),
            ("materials/noise.tex", tex(0, 2, 2, &[0, 0, 0, 0, 90, 0, 0, 0, 180, 0, 0, 0, 255, 0, 0, 0])),
        ])
    }

    fn picture(more: &str) -> String {
        format!(r#"{{"image": "models/a.json", "origin": "128 72 0", "size": "256 144", {more}}}"#)
    }

    /// A small wallpaper whose middle moves.
    pub fn package(width: u32, height: u32, strongest: u8) -> Vec<u8> {
        assert_eq!((width, height), (256, 144));
        with(&picture(&format!(r#""effects": {EFFECTS}"#)), strongest)
    }

    fn read(objects: &str) -> Result<Scene> {
        let path = std::env::temp_dir().join(format!("kwall scene {:?} {}.pkg", std::thread::current().id(), std::process::id()));
        std::fs::write(&path, with(objects, 100)).unwrap();
        let scene = Scene::read(&Package::open(&path).unwrap());
        std::fs::remove_file(path).unwrap();
        scene
    }

    #[test]
    fn a_scene_gives_its_picture_and_movements() {
        let scene = read(&picture(&format!(r#""effects": {EFFECTS}"#))).unwrap();
        let (shake, flow) = (scene.shake.unwrap(), scene.flow.unwrap());
        assert_eq!((scene.picture.width, scene.picture.height), (256, 144));
        assert_eq!((shake.speed, shake.strength, shake.bounds, shake.friction), (0.74, 0.2, [0.0, 1.0], [1.0, 1.0]));
        assert_eq!((flow.speed, flow.strength, flow.feather, flow.noise_scale), (0.21, 0.3, 0.4, 2.0));
    }

    #[test]
    fn scenes_it_cannot_show_right_are_refused() {
        let refused = |objects: String, why: &str| {
            let problem = read(&objects).err().unwrap_or_default();
            assert!(problem.contains(why), "{problem:?} should say {why:?}");
        };
        refused(String::new(), "no picture");
        refused(format!("{},{}", picture(r#""id": 1"#), picture(r#""id": 2"#)), "several pictures");
        refused(format!(r#"{},{{"particle": "snow.json"}}"#, picture(r#""id": 1"#)), "moving parts");
        refused(picture(r#""effects": [{"file": "effects/clouds/effect.json", "passes": [{}]}]"#), "clouds");
        refused(r#"{"image": "models/a.json", "origin": "10 72 0", "size": "20 144"}"#.into(), "does not fill");
        for part in [r#"{"particle": "snow.json", "visible": false}"#, r#"{"sound": ["wind.mp3"]}"#] {
            assert!(read(&format!("{},{part}", picture(r#""id": 1"#))).is_ok(), "{part} does not matter");
        }
    }
}
