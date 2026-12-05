//! Greyhaven's per-file content directories (#1558, #1564): one JSON file per vendor, creature
//! family, loot family or named area, compiled in so WASM and replays see the same content
//! without file I/O. Each loader lists its directory's files with [`content_files!`]; a test
//! checks every list matches its directory.

/// `[(file stem, contents)]` of `content/greyhaven/<dir>/<stem>.json`, compiled in.
macro_rules! content_files {
    ($dir:literal: $($stem:literal),+ $(,)?) => {
        [$((
            $stem,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../content/greyhaven/",
                $dir,
                "/",
                $stem,
                ".json"
            )),
        )),+]
    };
}
pub(super) use content_files;

/// The sorted stems of `files`.
#[cfg(test)]
pub(super) fn stems(files: &[(&str, &str)]) -> Vec<String> {
    let mut stems: Vec<String> = files.iter().map(|(stem, _)| (*stem).into()).collect();
    stems.sort();
    stems
}

/// The sorted stems of the JSON files in `content/greyhaven/<dir>`.
#[cfg(test)]
pub(super) fn listed(dir: &str) -> Vec<String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/greyhaven/");
    let mut stems: Vec<String> = std::fs::read_dir(format!("{path}{dir}"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    stems.sort();
    stems
}

/// A JSON object read as its entries in authored order, refusing a repeated key (a plain map
/// would keep only the last).
pub(super) struct Entries<T>(pub(super) Vec<(String, T)>);

impl<T> Default for Entries<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Entries<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{MapAccess, Visitor};
        use std::fmt;
        use std::marker::PhantomData;

        struct EntriesVisitor<T>(PhantomData<T>);
        impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for EntriesVisitor<T> {
            type Value = Entries<T>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object without repeated keys")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, T)> = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, T>()? {
                    if entries.iter().any(|(other, _)| *other == key) {
                        return Err(serde::de::Error::custom(format!("{key:?} appears twice")));
                    }
                    entries.push((key, value));
                }
                Ok(Entries(entries))
            }
        }
        deserializer.deserialize_map(EntriesVisitor(PhantomData))
    }
}

/// An object of `T`s by any key; the schema cannot say that keys do not repeat.
#[cfg(test)]
impl<T: schemars::JsonSchema> schemars::JsonSchema for Entries<T> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        format!("Entries_{}", T::schema_name()).into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "additionalProperties": generator.subschema_for::<T>(),
        })
    }
}
