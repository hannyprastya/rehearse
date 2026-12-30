use serde_yaml_ng::{Mapping, Value};

use crate::{Dur, Say, Selector};

/// How a guide shows a step (`show:`, beside its `say:`). All but `blur` is for a video.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Show {
    /// How close it looks at the step's element: 1 (the whole screen, written `false`) to 3.
    pub zoom: Option<f64>,
    /// How long the screen stays once the step is done.
    pub hold: Option<Dur>,
    /// Words beside the step's element.
    pub callout: Option<Say>,
    /// All but the step's element darkened.
    pub dim: bool,
    /// What the step's pictures don't show.
    pub blur: Vec<Selector>,
    /// What a voice says, in place of the step's `say:`.
    pub speak: Option<Speak>,
}

/// What a voice says for a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Speak {
    /// `false`: nothing.
    Nothing,
    Words(Say),
}

impl Show {
    pub const KEYS: &'static [&'static str] = &["zoom", "hold", "callout", "dim", "blur", "speak"];
    /// The closest a step may be shown.
    const CLOSEST: f64 = 3.0;
    const LONGEST: u64 = 60;

    pub(crate) fn from_value(v: Value) -> Result<Show, String> {
        let keys = Show::KEYS.join(", ");
        let Value::Mapping(map) = v else {
            return Err(format!("`show` is a map of {keys}, not {}", crate::values::kind(&v)));
        };
        if map.is_empty() {
            return Err(format!("`show` is empty: it has any of {keys}"));
        }
        let mut show = Show::default();
        for (k, v) in map {
            match k.as_str().unwrap_or_default() {
                "zoom" => {
                    show.zoom = match (&v, v.as_f64()) {
                        (Value::Bool(false), _) => Some(1.0),
                        (_, Some(z)) if (1.0..=Show::CLOSEST).contains(&z) => Some(z),
                        _ => return Err("`zoom` is 1 to 3, or false".into()),
                    }
                }
                "hold" => {
                    let hold: Dur = serde_yaml_ng::from_value(v).map_err(|e| format!("`hold`: {e}"))?;
                    if hold.0.as_secs_f64() > Show::LONGEST as f64 {
                        return Err(format!("`hold` is at most {}s", Show::LONGEST));
                    }
                    show.hold = Some(hold);
                }
                "callout" => show.callout = Some(Say::of("callout", v)?),
                "dim" => show.dim = v.as_bool().ok_or("`dim` is true or false")?,
                "blur" => show.blur = blur(v)?,
                "speak" => {
                    show.speak = Some(match v {
                        Value::Bool(false) => Speak::Nothing,
                        Value::Bool(true) => return Err("`speak` is words, or false for silence".into()),
                        v => Speak::Words(Say::of("speak", v)?),
                    });
                }
                other => return Err(format!("`show` has no `{other}`: it has {keys}")),
            }
        }
        Ok(show)
    }

    pub(crate) fn to_value(&self) -> Result<Value, String> {
        let mut m = Mapping::new();
        if let Some(z) = self.zoom {
            m.insert("zoom".into(), if z == 1.0 { false.into() } else { z.into() });
        }
        if let Some(h) = self.hold {
            m.insert("hold".into(), h.to_string().into());
        }
        if let Some(c) = &self.callout {
            m.insert("callout".into(), c.to_value());
        }
        if self.dim {
            m.insert("dim".into(), true.into());
        }
        if !self.blur.is_empty() {
            m.insert("blur".into(), serde_yaml_ng::to_value(&self.blur).map_err(|e| e.to_string())?);
        }
        if let Some(s) = &self.speak {
            m.insert(
                "speak".into(),
                match s {
                    Speak::Nothing => false.into(),
                    Speak::Words(w) => w.to_value(),
                },
            );
        }
        Ok(Value::Mapping(m))
    }
}

/// What not to show: a list of selectors.
fn blur(v: Value) -> Result<Vec<Selector>, String> {
    if !v.is_sequence() {
        return Err("`blur` is a list of selectors: [{ id: total }]".into());
    }
    let blur: Vec<Selector> = serde_yaml_ng::from_value(v).map_err(|e| format!("`blur`: {e}"))?;
    check_blur(&blur).map(|()| blur)
}

/// Each names something: an empty one would cover all there is, or nothing.
pub(crate) fn check_blur(blur: &[Selector]) -> Result<(), String> {
    for s in blur {
        if s.is_empty() {
            return Err("`blur` has an empty selector: say which element, such as { id: total }".into());
        }
        if s.reference.is_some() {
            return Err("`blur`: `ref` is for a session: name the element by its id or words".into());
        }
        s.validate().map_err(|e| format!("`blur`: {e}"))?;
    }
    Ok(())
}
