use serde_json::{Map, Value};

pub(super) struct Node<'a> {
    pub(super) path: String,
    object: &'a Map<String, Value>,
}

impl<'a> Node<'a> {
    pub(super) fn of(path: String, value: &'a Value) -> Result<Self, String> {
        match value.as_object() {
            Some(object) => Ok(Self { path, object }),
            None => Err(path),
        }
    }

    pub(super) const fn body(object: &'a Map<String, Value>) -> Self {
        Self { path: String::new(), object }
    }

    pub(super) fn only(&self, fields: &[&str]) -> Result<(), String> {
        match self.object.keys().find(|key| !fields.contains(&key.as_str())) {
            Some(key) => Err(self.at(key)),
            None => Ok(()),
        }
    }

    pub(super) fn at(&self, name: &str) -> String {
        if self.path.is_empty() { name.to_owned() } else { format!("{}.{name}", self.path) }
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.object.contains_key(name)
    }

    pub(super) fn read<T>(&self, name: &str, read: impl FnOnce(&'a Value) -> Option<T>) -> Result<T, String> {
        self.object.get(name).and_then(read).ok_or_else(|| self.at(name))
    }

    pub(super) fn number<T: TryFrom<u64>>(&self, name: &str) -> Result<T, String> {
        self.read(name, |value| T::try_from(value.as_u64()?).ok())
    }

    pub(super) fn number_or_null<T: TryFrom<u64>>(&self, name: &str) -> Result<Option<T>, String> {
        match self.object.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => self.number(name).map(Some),
        }
    }

    pub(super) fn number_or_told_null<T: TryFrom<u64>>(&self, name: &str) -> Result<Option<T>, String> {
        self.read(name, Some)?;
        self.number_or_null(name)
    }

    pub(super) fn flag(&self, name: &str) -> Result<bool, String> {
        self.read(name, Value::as_bool)
    }

    pub(super) fn child(&self, name: &str) -> Result<Node<'a>, String> {
        Self::of(self.at(name), self.read(name, Some)?)
    }

    pub(super) fn child_or_null(&self, name: &str) -> Result<Option<Node<'a>>, String> {
        match self.object.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => self.child(name).map(Some),
        }
    }

    pub(super) fn child_or_told_null(&self, name: &str) -> Result<Option<Node<'a>>, String> {
        self.read(name, Some)?;
        self.child_or_null(name)
    }

    pub(super) fn each<T>(&self, name: &str, read: impl Fn(Node<'a>) -> Result<T, String>) -> Result<Vec<T>, String> {
        let items = self.read(name, Value::as_array)?;
        let child = |(index, item)| read(Self::of(format!("{}[{index}]", self.at(name)), item)?);
        items.iter().enumerate().map(child).collect()
    }
}

pub(super) fn channels(value: &Value) -> Option<[u8; 3]> {
    let channels: Option<Vec<u8>> = value.as_array()?.iter().map(|one| u8::try_from(one.as_u64()?).ok()).collect();
    channels?.try_into().ok()
}

pub(super) fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

pub(super) fn name_of<T: PartialEq>(names: &[(&'static str, T)], one: &T) -> &'static str {
    names.iter().find(|(_, named)| named == one).map_or("", |(name, _)| name)
}

pub(super) fn by_name<T: Copy>(names: &[(&str, T)], given: &str) -> Option<T> {
    names.iter().find(|(name, _)| *name == given).map(|(_, one)| *one)
}

pub(super) fn named<T: Copy>(names: &[(&str, T)], told: &Value) -> Option<T> {
    by_name(names, told.as_str()?)
}
