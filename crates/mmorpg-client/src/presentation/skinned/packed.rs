//! The packed glTF asset-tooling publishes file by file (the Ranger figures and their equipment,
//! #866), read as published: `EXT_meshopt_compression` buffer views are decoded by meshoptimizer's
//! own decoder (the `meshopt` crate) and `KHR_mesh_quantization` attributes become floats, so the
//! ordinary `gltf` import reads them. Their KTX2 textures are transcoded with every bundle's
//! (`bundle_glb`).

use super::list_of as list;
use serde_json::Value;
use std::collections::BTreeSet;

/// The glTF extensions [`decode_views`] and [`dequantize`] resolve.
pub(super) const EXTENSIONS: [&str; 2] = ["EXT_meshopt_compression", "KHR_mesh_quantization"];

const FLOAT: u64 = 5126;

/// Replaces every compressed view of `json` with a view of its decoded bytes, appended to
/// `buffers` as a buffer of its own.
pub(super) fn decode_views(json: &mut Value, buffers: &mut Vec<Vec<u8>>) -> Result<(), String> {
    for view in json
        .get_mut("bufferViews")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let Some(packed) = view
            .get_mut("extensions")
            .and_then(Value::as_object_mut)
            .and_then(|extensions| extensions.remove("EXT_meshopt_compression"))
        else {
            continue;
        };
        if view["extensions"]
            .as_object()
            .is_some_and(serde_json::Map::is_empty)
        {
            view.as_object_mut().map(|view| view.remove("extensions"));
        }
        let size = |name: &str| packed[name].as_u64().unwrap_or(0) as usize;
        let (offset, length) = (size("byteOffset"), size("byteLength"));
        let source = buffers
            .get(size("buffer"))
            .and_then(|buffer| buffer.get(offset..offset + length))
            .ok_or("a compressed view lies outside its buffer")?;
        let data = decode(
            source,
            packed["mode"].as_str().unwrap_or_default(),
            packed["filter"].as_str().unwrap_or("NONE"),
            size("count"),
            size("byteStride"),
        )?;
        view["buffer"] = buffers.len().into();
        view["byteOffset"] = 0.into();
        view["byteLength"] = data.len().into();
        buffers.push(data);
    }
    Ok(())
}

/// Calls `$body` with `$element` the `[u32; K]` vertex of a `$stride`-byte stride (4 to 128).
macro_rules! by_stride {
    ($stride:expr, $element:ident => $body:expr, $($k:literal)*) => {
        match $stride {
            $(stride if stride == $k * 4 => {
                type $element = [u32; $k];
                $body
            })*
            stride => Err(format!("unsupported compressed vertex stride {stride}")),
        }
    };
}

/// meshoptimizer's quaternion filter (`decodeFilterQuat`, `vertexfilter.cpp`): three components
/// and, in the last one's low two bits, which component to rebuild; the rest of it is the
/// scale. The Rust port of the library (`meshopt-rs` 0.1.2) decodes it differently, which
/// posed every figure wrongly, so the browser build uses this one (#1291).
#[cfg(any(target_arch = "wasm32", test))]
fn decode_filter_quat(data: &mut [[i16; 4]]) {
    let scale = 1.0 / 2f32.sqrt();
    for q in data {
        // The scale, recovered from the last component with its index bits set.
        let ss = scale / f32::from(q[3] | 3);
        let [x, y, z] = [q[0], q[1], q[2]].map(|c| f32::from(c) * ss);
        // The fourth component is the root of what is left of a unit quaternion.
        let ww = 1.0 - x * x - y * y - z * z;
        let w = if ww >= 0.0 { ww } else { 0.0 }.sqrt();
        let rounded = |c: f32| (c * 32767.0 + if c >= 0.0 { 0.5 } else { -0.5 }) as i32 as i16;
        let index = (q[3] & 3) as usize;
        q[(index + 1) & 3] = rounded(x);
        q[(index + 2) & 3] = rounded(y);
        q[(index + 3) & 3] = rounded(z);
        q[index] = rounded(w);
    }
}

/// One compressed view's `count` elements of `stride` bytes, decoded and filtered, by
/// meshoptimizer's decoders in Rust (#1291): its C++ library does not build for the browser.
#[cfg(target_arch = "wasm32")]
fn decode(
    source: &[u8],
    mode: &str,
    filter: &str,
    count: usize,
    stride: usize,
) -> Result<Vec<u8>, String> {
    use meshopt_rs::{
        index::{buffer::decode_index_buffer, sequence::decode_index_sequence},
        vertex::{
            buffer::decode_vertex_buffer,
            filter::{decode_filter_exp, decode_filter_oct_8, decode_filter_oct_16},
        },
    };
    macro_rules! failed {
        () => {
            |error| format!("meshopt {mode} decode failed: {error:?}")
        };
    }
    match (mode, filter, stride) {
        ("TRIANGLES" | "INDICES", "NONE", 2 | 4) => {
            let mut data = vec![0u32; count];
            if mode == "INDICES" {
                decode_index_sequence(&mut data, source).map_err(failed!())?;
            } else {
                decode_index_buffer(&mut data, source).map_err(failed!())?;
            }
            Ok(if stride == 2 {
                let narrow: Vec<u16> = data.iter().map(|&index| index as u16).collect();
                bytemuck::cast_slice(&narrow).to_vec()
            } else {
                bytemuck::cast_slice(&data).to_vec()
            })
        }
        ("ATTRIBUTES", "OCTAHEDRAL", 4) => {
            let mut data = vec![[0u8; 4]; count];
            decode_vertex_buffer(&mut data, source).map_err(failed!())?;
            decode_filter_oct_8(&mut data);
            Ok(bytemuck::cast_slice(&data).to_vec())
        }
        ("ATTRIBUTES", "OCTAHEDRAL", 8) => {
            let mut data = vec![[0u16; 4]; count];
            decode_vertex_buffer(&mut data, source).map_err(failed!())?;
            decode_filter_oct_16(&mut data);
            Ok(bytemuck::cast_slice(&data).to_vec())
        }
        ("ATTRIBUTES", "QUATERNION", 8) => {
            let mut data = vec![[0i16; 4]; count];
            decode_vertex_buffer(&mut data, source).map_err(failed!())?;
            decode_filter_quat(&mut data);
            Ok(bytemuck::cast_slice(&data).to_vec())
        }
        ("ATTRIBUTES", "NONE" | "EXPONENTIAL", stride) => by_stride!(stride, Vertex => {
            let mut data = vec![Vertex::default(); count];
            decode_vertex_buffer(&mut data, source).map_err(failed!())?;
            if filter == "EXPONENTIAL" {
                decode_filter_exp(bytemuck::cast_slice_mut(&mut data));
            }
            Ok(bytemuck::cast_slice(&data).to_vec())
        }, 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32),
        _ => Err(format!(
            "unsupported compressed view: mode {mode}, filter {filter}, stride {stride}"
        )),
    }
}

/// One compressed view's `count` elements of `stride` bytes, decoded and filtered.
#[cfg(not(target_arch = "wasm32"))]
fn decode(
    source: &[u8],
    mode: &str,
    filter: &str,
    count: usize,
    stride: usize,
) -> Result<Vec<u8>, String> {
    let failed = |error: meshopt::Error| format!("meshopt {mode} decode failed: {error}");
    match (mode, filter, stride) {
        ("TRIANGLES", "NONE", 2) => meshopt::decode_index_buffer::<u16>(source, count)
            .map(|data| bytemuck::cast_slice(&data).to_vec())
            .map_err(failed),
        ("TRIANGLES", "NONE", 4) => meshopt::decode_index_buffer::<u32>(source, count)
            .map(|data| bytemuck::cast_slice(&data).to_vec())
            .map_err(failed),
        ("INDICES", "NONE", 2) => meshopt::decode_index_sequence::<u16>(source, count)
            .map(|data| bytemuck::cast_slice(&data).to_vec())
            .map_err(failed),
        ("INDICES", "NONE", 4) => meshopt::decode_index_sequence::<u32>(source, count)
            .map(|data| bytemuck::cast_slice(&data).to_vec())
            .map_err(failed),
        ("ATTRIBUTES", "OCTAHEDRAL", 4) => {
            let mut data =
                meshopt::decode_vertex_buffer::<[i8; 4]>(source, count).map_err(failed)?;
            meshopt::decode_filter_oct(&mut data);
            Ok(bytemuck::cast_slice(&data).to_vec())
        }
        ("ATTRIBUTES", "OCTAHEDRAL", 8) => {
            let mut data =
                meshopt::decode_vertex_buffer::<[i16; 4]>(source, count).map_err(failed)?;
            meshopt::decode_filter_oct(&mut data);
            Ok(bytemuck::cast_slice(&data).to_vec())
        }
        ("ATTRIBUTES", "QUATERNION", 8) => {
            let mut data =
                meshopt::decode_vertex_buffer::<[i16; 4]>(source, count).map_err(failed)?;
            meshopt::decode_filter_quat(&mut data);
            Ok(bytemuck::cast_slice(&data).to_vec())
        }
        ("ATTRIBUTES", "NONE" | "EXPONENTIAL", stride) => by_stride!(stride, Vertex => {
            let mut data = meshopt::decode_vertex_buffer::<Vertex>(source, count).map_err(failed)?;
            if filter == "EXPONENTIAL" {
                meshopt::decode_filter_exp(&mut data);
            }
            Ok(bytemuck::cast_slice(&data).to_vec())
        }, 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32),
        _ => Err(format!(
            "unsupported compressed view: mode {mode}, filter {filter}, stride {stride}"
        )),
    }
}

/// Rewrites every quantized vertex attribute, morph target and animation output of `json` as
/// floats, each appended to `buffers` as a buffer of its own; joints and indices stay integers.
pub(super) fn dequantize(json: &mut Value, buffers: &mut Vec<Vec<u8>>) -> Result<(), String> {
    let mut quantized = BTreeSet::new();
    let index = |value: &Value| value.as_u64().map(|index| index as usize);
    for primitive in list(&json["meshes"])
        .iter()
        .flat_map(|mesh| list(&mesh["primitives"]))
    {
        for (name, accessor) in primitive["attributes"].as_object().into_iter().flatten() {
            if !name.starts_with("JOINTS_") {
                quantized.extend(index(accessor));
            }
        }
        for target in list(&primitive["targets"]) {
            quantized.extend(
                target
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(_, a)| index(a)),
            );
        }
    }
    for sampler in list(&json["animations"])
        .iter()
        .flat_map(|animation| list(&animation["samplers"]))
    {
        quantized.extend(index(&sampler["output"]));
    }
    for accessor_index in quantized {
        let accessor = &json["accessors"][accessor_index];
        let component = accessor["componentType"].as_u64().unwrap_or(FLOAT);
        if component == FLOAT {
            continue;
        }
        if accessor.get("sparse").is_some() {
            return Err(format!("quantized accessor {accessor_index} is sparse"));
        }
        let normalized = accessor["normalized"].as_bool().unwrap_or(false);
        let convert = |value: f64| to_float(component, normalized, value);
        let width = components(accessor["type"].as_str().unwrap_or("SCALAR"));
        let count = accessor["count"].as_u64().unwrap_or(0) as usize;
        let view = index(&accessor["bufferView"]);
        let floats = view
            .map(|view| {
                let view = &json["bufferViews"][view];
                let read = Elements {
                    view,
                    accessor,
                    count,
                    width,
                };
                match component {
                    5120 => read.floats(buffers, |[b]| convert(f64::from(b as i8))),
                    5121 => read.floats(buffers, |[b]| convert(f64::from(b))),
                    5122 => read.floats(buffers, |b| convert(f64::from(i16::from_le_bytes(b)))),
                    5123 => read.floats(buffers, |b| convert(f64::from(u16::from_le_bytes(b)))),
                    _ => read.floats(buffers, |b| convert(f64::from(u32::from_le_bytes(b)))),
                }
            })
            .transpose()?;
        let bounds: Vec<(&str, Value)> = ["min", "max"]
            .into_iter()
            .filter_map(|name| {
                let values = accessor[name].as_array()?;
                let floats = values
                    .iter()
                    .map(|value| Value::from(f64::from(convert(value.as_f64().unwrap_or(0.)))))
                    .collect();
                Some((name, Value::Array(floats)))
            })
            .collect();
        let new_view = floats.map(|bytes| {
            let views = json["bufferViews"].as_array().map_or(0, Vec::len);
            json["bufferViews"]
                .as_array_mut()
                .expect("a quantized accessor's document has views")
                .push(serde_json::json!({
                    "buffer": buffers.len(), "byteOffset": 0, "byteLength": bytes.len()
                }));
            buffers.push(bytes);
            views
        });
        let accessor = &mut json["accessors"][accessor_index];
        if let Some(object) = accessor.as_object_mut() {
            object.remove("normalized");
            object.remove("byteOffset");
            object.insert("componentType".into(), FLOAT.into());
            if let Some(view) = new_view {
                object.insert("bufferView".into(), view.into());
            }
            for (name, values) in bounds {
                object.insert(name.into(), values);
            }
        }
    }
    Ok(())
}

fn components(kind: &str) -> usize {
    match kind {
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" | "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        _ => 1,
    }
}

/// A component value as a float: normalized integers per the glTF specification, other values as
/// they are.
fn to_float(component: u64, normalized: bool, value: f64) -> f32 {
    let value = if normalized {
        match component {
            5120 => (value / 127.).max(-1.),
            5121 => value / 255.,
            5122 => (value / 32767.).max(-1.),
            5123 => value / 65535.,
            _ => value,
        }
    } else {
        value
    };
    value as f32
}

/// The elements of an integer accessor in its view, `width` components each.
struct Elements<'a> {
    view: &'a Value,
    accessor: &'a Value,
    count: usize,
    width: usize,
}

impl Elements<'_> {
    /// Every component, `N` bytes wide, through `convert` as the bytes of a float accessor.
    fn floats<const N: usize>(
        &self,
        buffers: &[Vec<u8>],
        convert: impl Fn([u8; N]) -> f32,
    ) -> Result<Vec<u8>, String> {
        let buffer = self.view["buffer"]
            .as_u64()
            .and_then(|buffer| buffers.get(buffer as usize))
            .ok_or("a quantized accessor's view names no buffer")?;
        let start = self.view["byteOffset"].as_u64().unwrap_or(0) as usize
            + self.accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
        let size = N * self.width;
        let stride = self.view["byteStride"]
            .as_u64()
            .map_or(size, |stride| stride as usize);
        let mut floats = Vec::with_capacity(self.count * self.width * 4);
        for element in 0..self.count {
            let at = start + element * stride;
            let source = buffer
                .get(at..at + size)
                .ok_or("a quantized accessor lies outside its buffer")?;
            for &component in source.as_chunks::<N>().0 {
                floats.extend_from_slice(&convert(component).to_le_bytes());
            }
        }
        Ok(floats)
    }
}

#[cfg(test)]
mod tests {

    /// Quantized components become the floats the specification names, from interleaved views too.
    #[test]
    fn quantized_attributes_become_floats() {
        let mut json = serde_json::json!({
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "JOINTS_0": 2}}]}],
            "accessors": [
                {"bufferView": 0, "componentType": 5122, "count": 2, "type": "VEC3", "min": [-2, 1, 0]},
                {"bufferView": 0, "byteOffset": 6, "componentType": 5120, "normalized": true, "count": 2, "type": "VEC2"},
                {"bufferView": 0, "byteOffset": 6, "componentType": 5121, "count": 2, "type": "VEC2"}
            ],
            "bufferViews": [{"buffer": 0, "byteOffset": 4, "byteLength": 16, "byteStride": 8}]
        });
        let mut packed = vec![9_u8; 4];
        for (position, normal) in [([1_i16, -2, 300], [127_i8, -128]), ([0, 5, 7], [0, -127])] {
            packed.extend(position.iter().flat_map(|value| value.to_le_bytes()));
            packed.extend(normal.map(|value| value as u8));
        }
        let mut buffers = vec![packed];
        super::dequantize(&mut json, &mut buffers).unwrap();
        let floats = |accessor: usize| -> Vec<f32> {
            assert_eq!(json["accessors"][accessor]["componentType"], 5126);
            let view = json["accessors"][accessor]["bufferView"].as_u64().unwrap() as usize;
            let buffer = json["bufferViews"][view]["buffer"].as_u64().unwrap() as usize;
            bytemuck::pod_collect_to_vec(&buffers[buffer])
        };
        assert_eq!(floats(0), [1., -2., 300., 0., 5., 7.]);
        assert_eq!(floats(1), [1., -1., 0., -1.]);
        assert_eq!(
            json["accessors"][0]["min"],
            serde_json::json!([-2., 1., 0.])
        );
        assert_eq!(json["accessors"][2]["componentType"], 5121);
    }

    /// The browser's quaternion filter gives what meshoptimizer's own gives (#1291), to within a
    /// rounding step, over every component index and the scales of 4 to 16-bit encodings.
    #[test]
    fn the_quaternion_filter_matches_meshoptimizer() {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        // Unit quaternions as meshoptimizer's `encodeFilterQuat` stores them: the three
        // components beside the largest, scaled by √2 × (2^(bits−1) − 1), then that scale with
        // the largest one's index in its low two bits.
        let encoded: Vec<[i16; 4]> = (0..20_000)
            .map(|_| {
                let bits = 4 + (next() % 13) as u32;
                let range = ((1i32 << (bits - 1)) - 1) as f32;
                let mut q = [0f32; 4].map(|_| (next() % 2001) as f32 / 1000.0 - 1.0);
                let length = q.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-3);
                q = q.map(|c| c / length);
                let largest = (0..4)
                    .max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs()))
                    .unwrap();
                let sign = if q[largest] < 0.0 { -1.0 } else { 1.0 };
                let stored = |offset: usize| {
                    (q[(largest + offset) & 3] * sign * 2f32.sqrt() * range).round() as i16
                };
                [
                    stored(1),
                    stored(2),
                    stored(3),
                    ((range as i16) & !3) | largest as i16,
                ]
            })
            .collect();
        let mut expected = encoded.clone();
        meshopt::decode_filter_quat(&mut expected);
        let mut decoded = encoded.clone();
        super::decode_filter_quat(&mut decoded);
        // The library rounds a few values the other way: one step of 1/32767 at most, in well
        // under 1 % of the quaternions.
        let step = |i: usize| (0..4).map(|c| (decoded[i][c] - expected[i][c]).abs()).max();
        let differing = (0..decoded.len())
            .filter(|&i| decoded[i] != expected[i])
            .count();
        assert!(
            (0..decoded.len()).all(|i| step(i) <= Some(1)),
            "{encoded:?}"
        );
        assert!(
            differing * 100 < decoded.len(),
            "{differing} of {}",
            decoded.len()
        );
    }
}
