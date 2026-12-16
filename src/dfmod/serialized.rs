//! Unity serialized files: the objects of an asset bundle (texts, textures,
//! meshes, materials, the objects of prefabs…), each described by a type
//! tree the file carries, as Unity 2019 (which Daggerfall Unity is built
//! with) writes them. [`SerializedFile::read`] reads any object through its
//! type tree into a [`Value`].

use std::collections::HashMap;
use std::ops::Range;

/// The oldest and newest serialized file versions read (Unity 5.5 to 2020).
const VERSIONS: std::ops::RangeInclusive<u32> = 17..=22;
/// Flag of a type tree node: the stream is aligned to 4 bytes after it.
const ALIGN_AFTER: u32 = 0x4000;
/// Unity's class numbers of the objects read here.
pub const GAME_OBJECT: i32 = 1;
pub const TRANSFORM: i32 = 4;
pub const MATERIAL: i32 = 21;
pub const MESH_RENDERER: i32 = 23;
pub const MONO_BEHAVIOUR: i32 = 114;
pub const TEXTURE_2D: i32 = 28;
pub const MESH_FILTER: i32 = 33;
pub const MESH: i32 = 43;
pub const TEXT_ASSET: i32 = 49;
pub const ASSET_BUNDLE: i32 = 142;

/// Unity's common strings, which type trees name by their offset in this list
/// (with the top bit set) rather than spelling them out.
const COMMON_STRINGS: &[&str] = &[
    "AABB",
    "AnimationClip",
    "AnimationCurve",
    "AnimationState",
    "Array",
    "Base",
    "BitField",
    "bitset",
    "bool",
    "char",
    "ColorRGBA",
    "Component",
    "data",
    "deque",
    "double",
    "dynamic_array",
    "FastPropertyName",
    "first",
    "float",
    "Font",
    "GameObject",
    "Generic Mono",
    "GradientNEW",
    "GUID",
    "GUIStyle",
    "int",
    "list",
    "long long",
    "map",
    "Matrix4x4f",
    "MdFour",
    "MonoBehaviour",
    "MonoScript",
    "m_ByteSize",
    "m_Curve",
    "m_EditorClassIdentifier",
    "m_EditorHideFlags",
    "m_Enabled",
    "m_ExtensionPtr",
    "m_GameObject",
    "m_Index",
    "m_IsArray",
    "m_IsStatic",
    "m_MetaFlag",
    "m_Name",
    "m_ObjectHideFlags",
    "m_PrefabInternal",
    "m_PrefabParentObject",
    "m_Script",
    "m_StaticEditorFlags",
    "m_Type",
    "m_Version",
    "Object",
    "pair",
    "PPtr<Component>",
    "PPtr<GameObject>",
    "PPtr<Material>",
    "PPtr<MonoBehaviour>",
    "PPtr<MonoScript>",
    "PPtr<Object>",
    "PPtr<Prefab>",
    "PPtr<Sprite>",
    "PPtr<TextAsset>",
    "PPtr<Texture>",
    "PPtr<Texture2D>",
    "PPtr<Transform>",
    "Prefab",
    "Quaternionf",
    "Rectf",
    "RectInt",
    "RectOffset",
    "second",
    "set",
    "short",
    "size",
    "SInt16",
    "SInt32",
    "SInt64",
    "SInt8",
    "staticvector",
    "string",
    "TextAsset",
    "TextMesh",
    "Texture",
    "Texture2D",
    "Transform",
    "TypelessData",
    "UInt16",
    "UInt32",
    "UInt64",
    "UInt8",
    "unsigned int",
    "unsigned long long",
    "unsigned short",
    "vector",
    "Vector2f",
    "Vector3f",
    "Vector4f",
    "m_ScriptingClassIdentifier",
    "Gradient",
    "Type*",
    "int2_storage",
    "int3_storage",
    "BoundsInt",
    "m_CorrespondingSourceObject",
    "m_PrefabInstance",
    "m_PrefabAsset",
    "FileSize",
    "Hash128",
];

/// A value read through a type tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    /// Bytes of the file (an array of bytes, or typeless data), by where they are.
    Bytes(Range<usize>),
    Array(Vec<Value>),
    /// The fields of a structure, in order.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// The field `name` of a structure.
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Self::Object(fields) => fields.iter().find(|(field, _)| field == name).map(|(_, value)| value),
            _ => None,
        }
    }

    /// The value at `path`, fields separated by `/`.
    pub fn at(&self, path: &str) -> Option<&Value> {
        path.split('/').try_fold(self, |value, name| value.get(name))
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Int(value) => Some(value),
            Self::Bool(value) => Some(i64::from(value)),
            Self::Float(value) => Some(value as i64),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Self::Float(value) => Some(value as f32),
            Self::Int(value) => Some(value as f32),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_array(&self) -> &[Value] {
        match self {
            Self::Array(items) => items,
            _ => &[],
        }
    }

    pub fn as_bytes(&self) -> Option<Range<usize>> {
        match self {
            Self::Bytes(range) => Some(range.clone()),
            _ => None,
        }
    }

    /// The field `name` as a number, or 0.
    pub fn int(&self, name: &str) -> i64 {
        self.get(name).and_then(Value::as_i64).unwrap_or(0)
    }

    /// The field `name` as a number, or 0.
    pub fn float(&self, name: &str) -> f32 {
        self.get(name).and_then(Value::as_f32).unwrap_or(0.0)
    }

    /// The object a pointer field names: its path id, if it is in this file.
    pub fn pointer(&self, name: &str) -> Option<i64> {
        let pointer = self.get(name)?;
        (pointer.int("m_FileID") == 0).then(|| pointer.int("m_PathID")).filter(|&id| id != 0)
    }

    /// The three numbers of a vector field (`x`, `y`, `z`).
    pub fn vec3(&self, name: &str) -> glam::Vec3 {
        self.get(name).map_or(glam::Vec3::ZERO, |value| {
            glam::Vec3::new(value.float("x"), value.float("y"), value.float("z"))
        })
    }
}

/// One node of a type tree.
#[derive(Debug, Clone)]
struct TypeNode {
    level: u8,
    type_name: String,
    name: String,
    meta: u32,
}

/// An object of the file: where its data is and the type tree it is read with.
#[derive(Debug, Clone)]
pub struct ObjectInfo {
    pub path_id: i64,
    pub class_id: i32,
    start: usize,
    end: usize,
    type_index: usize,
}

/// A serialized file of a bundle.
pub struct SerializedFile {
    pub data: Vec<u8>,
    types: Vec<Vec<TypeNode>>,
    pub objects: Vec<ObjectInfo>,
    by_path_id: HashMap<i64, usize>,
}

impl SerializedFile {
    /// Parses the serialized file `data`.
    pub fn parse(data: Vec<u8>) -> Result<Self, String> {
        let header = |at: usize| -> Result<u32, String> {
            data.get(at..at + 4)
                .map(|bytes| u32::from_be_bytes(bytes.try_into().unwrap_or([0; 4])))
                .ok_or_else(|| "its objects' file is cut short".to_string())
        };
        let version = header(8)?;
        if !VERSIONS.contains(&version) {
            return Err(format!(
                "its objects are in a version of Unity's format ({version}) this editor cannot read"
            ));
        }
        let big_endian = *data.get(16).ok_or("its objects' file is cut short")? != 0;
        if big_endian {
            return Err("its objects are stored big-endian, which this editor cannot read".to_string());
        }
        let (mut reader, data_offset) = match version >= 22 {
            true => {
                let at = |offset: usize| -> Result<u64, String> {
                    data.get(offset..offset + 8)
                        .map(|bytes| u64::from_be_bytes(bytes.try_into().unwrap_or([0; 8])))
                        .ok_or_else(|| "its objects' file is cut short".to_string())
                };
                (Reader::new(&data, 48), at(32)? as usize)
            }
            false => (Reader::new(&data, 20), header(12)? as usize),
        };
        reader.string()?; // The Unity version.
        reader.i32()?; // The platform.
        let has_type_trees = reader.u8()? != 0;
        if !has_type_trees {
            return Err("its objects carry no type trees, which this editor needs to read them".to_string());
        }
        let type_count = reader.i32()?.max(0) as usize;
        let mut types = Vec::with_capacity(type_count);
        let mut class_ids = Vec::with_capacity(type_count);
        for _ in 0..type_count {
            let class_id = reader.i32()?;
            reader.u8()?; // Stripped.
            let script_index = reader.i16()?;
            if class_id == 114 || script_index >= 0 {
                reader.skip(16)?; // The script's hash.
            }
            reader.skip(16)?; // The type's hash.
            let node_count = reader.i32()?.max(0) as usize;
            let strings_size = reader.i32()?.max(0) as usize;
            let node_size = if version >= 19 { 32 } else { 24 };
            let nodes_start = reader.position;
            reader.skip(node_count * node_size)?;
            let strings = reader.bytes(strings_size)?;
            let string_at = |offset: u32| -> String {
                match offset & 0x8000_0000 != 0 {
                    true => common_string(offset & 0x7fff_ffff),
                    false => {
                        let rest = strings.get(offset as usize..).unwrap_or_default();
                        let end = rest.iter().position(|&byte| byte == 0).unwrap_or(rest.len());
                        String::from_utf8_lossy(&rest[..end]).into_owned()
                    }
                }
            };
            let mut nodes = Vec::with_capacity(node_count);
            for index in 0..node_count {
                let mut node = Reader::new(&data, nodes_start + index * node_size);
                node.u16()?; // Version.
                let level = node.u8()?;
                node.u8()?; // Flags.
                let type_name = string_at(node.u32()?);
                let name = string_at(node.u32()?);
                node.i32()?; // Size.
                node.i32()?; // Index.
                let meta = node.u32()?;
                nodes.push(TypeNode { level, type_name, name, meta });
            }
            if version >= 21 {
                let dependencies = reader.i32()?.max(0) as usize;
                reader.skip(dependencies * 4)?;
            }
            types.push(nodes);
            class_ids.push(class_id);
        }
        let object_count = reader.i32()?.max(0) as usize;
        let mut objects = Vec::with_capacity(object_count);
        for _ in 0..object_count {
            reader.align();
            let path_id = reader.i64()?;
            let start = match version >= 22 {
                true => reader.i64()? as usize,
                false => reader.u32()? as usize,
            } + data_offset;
            let size = reader.u32()? as usize;
            let type_index = reader.i32()?.max(0) as usize;
            let class_id = *class_ids.get(type_index).ok_or("an object of it has an unknown type")?;
            objects.push(ObjectInfo { path_id, class_id, start, end: start + size, type_index });
        }
        let by_path_id = objects.iter().enumerate().map(|(index, object)| (object.path_id, index)).collect();
        Ok(Self { data, types, objects, by_path_id })
    }

    /// The object with `path_id`, if the file has it.
    pub fn object(&self, path_id: i64) -> Option<&ObjectInfo> {
        self.by_path_id.get(&path_id).map(|&index| &self.objects[index])
    }

    /// Reads `object` through its type tree.
    pub fn read(&self, object: &ObjectInfo) -> Result<Value, String> {
        let nodes = self.types.get(object.type_index).ok_or("an object has an unknown type")?;
        if nodes.is_empty() {
            return Err("an object's type has no fields".to_string());
        }
        let mut reader = Reader::new(&self.data[..object.end.min(self.data.len())], object.start);
        read_node(nodes, 0, &mut reader)
    }

    /// Reads the object with `path_id`.
    pub fn read_id(&self, path_id: i64) -> Result<Value, String> {
        let object = self.object(path_id).ok_or_else(|| format!("object {path_id} is missing"))?;
        self.read(object)
    }

    /// The text of a text asset (or any byte field) `value`.
    pub fn text(&self, value: &Value) -> String {
        match value {
            Value::String(text) => text.clone(),
            Value::Bytes(range) => String::from_utf8_lossy(&self.data[range.clone()]).into_owned(),
            _ => String::new(),
        }
    }
}

/// The common string at `offset` in [`COMMON_STRINGS`] joined by zero bytes.
fn common_string(offset: u32) -> String {
    let mut at = 0;
    for text in COMMON_STRINGS {
        if at == offset {
            return text.to_string();
        }
        at += text.len() as u32 + 1;
    }
    format!("common{offset}")
}

/// The children of node `index` (the nodes one level below it, up to the next at its level).
fn children(nodes: &[TypeNode], index: usize) -> Vec<usize> {
    let level = nodes[index].level;
    let mut found = Vec::new();
    for (child, node) in nodes.iter().enumerate().skip(index + 1) {
        if node.level <= level {
            break;
        }
        if node.level == level + 1 {
            found.push(child);
        }
    }
    found
}

/// Reads node `index` of `nodes`.
fn read_node(nodes: &[TypeNode], index: usize, reader: &mut Reader<'_>) -> Result<Value, String> {
    let node = &nodes[index];
    let value = match node.type_name.as_str() {
        "bool" => Value::Bool(reader.u8()? != 0),
        "SInt8" => Value::Int(i64::from(reader.u8()? as i8)),
        "UInt8" | "char" => Value::Int(i64::from(reader.u8()?)),
        "SInt16" | "short" => Value::Int(i64::from(reader.i16()?)),
        "UInt16" | "unsigned short" => Value::Int(i64::from(reader.u16()?)),
        "SInt32" | "int" => Value::Int(i64::from(reader.i32()?)),
        "UInt32" | "unsigned int" | "Type*" => Value::Int(i64::from(reader.u32()?)),
        "SInt64" | "long long" => Value::Int(reader.i64()?),
        "UInt64" | "unsigned long long" | "FileSize" => Value::Int(reader.i64()?),
        "float" => Value::Float(f64::from(reader.f32()?)),
        "double" => Value::Float(reader.f64()?),
        "string" => {
            let length = reader.i32()?.max(0) as usize;
            let text = String::from_utf8_lossy(reader.bytes(length)?).into_owned();
            reader.align();
            Value::String(text)
        }
        "TypelessData" => {
            let length = reader.i32()?.max(0) as usize;
            let start = reader.position;
            reader.skip(length)?;
            Value::Bytes(start..start + length)
        }
        _ => {
            let kids = children(nodes, index);
            match kids.as_slice() {
                [array] if nodes[*array].type_name == "Array" => read_array(nodes, *array, reader)?,
                _ => {
                    let mut fields = Vec::with_capacity(kids.len());
                    for child in kids {
                        fields.push((nodes[child].name.clone(), read_node(nodes, child, reader)?));
                    }
                    Value::Object(fields)
                }
            }
        }
    };
    if node.meta & ALIGN_AFTER != 0 {
        reader.align();
    }
    Ok(value)
}

/// Reads the array node `index` (its size, then its elements).
fn read_array(nodes: &[TypeNode], index: usize, reader: &mut Reader<'_>) -> Result<Value, String> {
    let kids = children(nodes, index);
    let element = *kids.get(1).ok_or("an array type has no element type")?;
    let count = reader.i32()?.max(0) as usize;
    let value = match nodes[element].type_name.as_str() {
        "UInt8" | "char" => {
            let start = reader.position;
            reader.skip(count)?;
            Value::Bytes(start..start + count)
        }
        _ => {
            let mut items = Vec::with_capacity(count.min(1 << 16));
            for _ in 0..count {
                items.push(read_node(nodes, element, reader)?);
            }
            Value::Array(items)
        }
    };
    if nodes[index].meta & ALIGN_AFTER != 0 {
        reader.align();
    }
    Ok(value)
}

/// Reads little-endian values of a serialized file.
struct Reader<'data> {
    data: &'data [u8],
    position: usize,
}

impl<'data> Reader<'data> {
    fn new(data: &'data [u8], position: usize) -> Self {
        Self { data, position }
    }

    fn bytes(&mut self, count: usize) -> Result<&'data [u8], String> {
        let bytes =
            self.data.get(self.position..self.position + count).ok_or("an object of it is cut short")?;
        self.position += count;
        Ok(bytes)
    }

    fn skip(&mut self, count: usize) -> Result<(), String> {
        self.bytes(count).map(|_| ())
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        self.bytes(N)?.try_into().map_err(|_| "an object of it is cut short".to_string())
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take()?))
    }

    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.take()?))
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take()?))
    }

    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.take()?))
    }

    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take()?))
    }

    fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(self.take()?))
    }

    /// A string ended by a zero byte.
    fn string(&mut self) -> Result<String, String> {
        let rest = self.data.get(self.position..).ok_or("it is cut short")?;
        let end = rest.iter().position(|&byte| byte == 0).ok_or("it is cut short")?;
        let text = String::from_utf8_lossy(&rest[..end]).into_owned();
        self.position += end + 1;
        Ok(text)
    }

    fn align(&mut self) {
        self.position = self.position.div_ceil(4) * 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_strings_are_found_by_their_offsets() {
        assert_eq!(common_string(0), "AABB");
        assert_eq!(common_string(427), "m_Name");
        assert_eq!(common_string(1161), "Hash128");
        assert_eq!(common_string(3), "common3");
    }
}
