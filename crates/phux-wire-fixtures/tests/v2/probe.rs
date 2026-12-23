//! Asks a derived `Deserialize` which names it was written with.

use std::fmt;

use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, IntoDeserializer, VariantAccess,
    Visitor,
};

/// The names in a type: an enum's choices, each followed by its fields as
/// `choice.field`, or a struct's fields. Empty for a struct that keeps
/// unknown fields, whose derive does not say.
pub fn names<T: DeserializeOwned>() -> Vec<String> {
    let Err(Names(first)) = T::deserialize(Ask(None)) else {
        panic!("nothing was given, and it was read");
    };
    let mut all = Vec::new();
    for name in first {
        all.push((*name).to_owned());
        let Err(Names(inside)) = T::deserialize(Ask(Some(name))) else {
            continue;
        };
        all.extend(inside.iter().map(|field| format!("{name}.{field}")));
    }
    all.sort();
    all
}

/// Answers the first question about names with those names, or, for one
/// choice of an enum, goes into it and answers about its fields.
struct Ask(Option<&'static str>);

#[derive(Debug)]
struct Names(&'static [&'static str]);

impl fmt::Display for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl std::error::Error for Names {}

impl serde::de::Error for Names {
    fn custom<M: fmt::Display>(_: M) -> Self {
        Self(&[])
    }
}

impl<'de> Deserializer<'de> for Ask {
    type Error = Names;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Names> {
        Err(Names(&[]))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        names: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Names> {
        self.0
            .map_or(Err(Names(names)), |name| visitor.visit_enum(Choice(name)))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        names: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Names> {
        Err(Names(if self.0.is_none() { names } else { &[] }))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map identifier ignored_any
    }
}

struct Choice(&'static str);

impl<'de> EnumAccess<'de> for Choice {
    type Error = Names;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Names> {
        let name = IntoDeserializer::<Names>::into_deserializer(self.0);
        Ok((seed.deserialize(name)?, self))
    }
}

impl<'de> VariantAccess<'de> for Choice {
    type Error = Names;

    fn unit_variant(self) -> Result<(), Names> {
        Err(Names(&[]))
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, _: T) -> Result<T::Value, Names> {
        Err(Names(&["(value)"]))
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, _: V) -> Result<V::Value, Names> {
        Err(Names(&["(values)"]))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        names: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Names> {
        Err(Names(names))
    }
}
