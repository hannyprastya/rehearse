//! Where a step of a flow stands in its file.
//!
//! The YAML reader tells a place only in an error. What is wrong with a step by itself is told while it
//! is read, so its place comes with it; what is wrong with it in its flow is known only once all of the
//! flow is read. Then the text is read again, up to that step, which is refused.

use std::fmt;

use serde::de::{Deserialize, DeserializeSeed, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// The line and the column of a step, from 1. `list` is `steps` or `teardown`, `n` the step in it, from 0.
pub(crate) fn of_step(text: &str, list: &str, n: usize) -> Option<(usize, usize)> {
    let refused = StepAt { list, n }.deserialize(serde_yaml_ng::Deserializer::from_str(text)).err()?;
    refused.location().map(|l| (l.line(), l.column()))
}

/// A flow, one step of whose lists is refused.
struct StepAt<'a> {
    list: &'a str,
    n: usize,
}

impl<'de> DeserializeSeed<'de> for StepAt<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for StepAt<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a flow")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if key == self.list {
                map.next_value_seed(Nth(self.n))?;
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(())
    }
}

/// A list of steps, one of which is refused.
struct Nth(usize);

impl<'de> DeserializeSeed<'de> for Nth {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Nth {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list of steps")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        for _ in 0..self.0 {
            seq.next_element::<IgnoredAny>()?;
        }
        seq.next_element::<Refused>()?;
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(())
    }
}

/// The step refused, once its own map is read: as one with a fault of its own is, so the place is the same.
struct Refused;

impl<'de> Deserialize<'de> for Refused {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(RefusedMap)
    }
}

struct RefusedMap;

impl<'de> Visitor<'de> for RefusedMap {
    type Value = Refused;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a step")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Refused, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Err(A::Error::custom("this step"))
    }
}
