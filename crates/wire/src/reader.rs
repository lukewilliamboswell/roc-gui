//! Little-endian readers and writers for wire data.

use crate::Result;

#[derive(Clone)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub fn done(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The bytes not read yet.
    pub fn rest(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn raw(&mut self, len: usize) -> Result<&'a [u8]> {
        let (bytes, rest) = self
            .bytes
            .split_at_checked(len)
            .ok_or("truncated wire data")?;
        self.bytes = rest;
        Ok(bytes)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.raw(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.raw(2)?.try_into().unwrap()))
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.raw(4)?.try_into().unwrap()))
    }

    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.raw(8)?.try_into().unwrap()))
    }

    pub fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.raw(8)?.try_into().unwrap()))
    }

    pub fn string(&mut self) -> Result<&'a str> {
        let len = self.u32()? as usize;
        std::str::from_utf8(self.raw(len)?).map_err(|_| "invalid UTF-8 in wire data".into())
    }

    pub fn str(&mut self) -> Result<String> {
        self.string().map(str::to_owned)
    }

    /// The local name of an element. Every element of the vocabulary is a
    /// plain one: the HTML namespace and no prefix.
    pub fn element_name(&mut self) -> Result<String> {
        match self.plain_name()? {
            (0, local) => Ok(local),
            (_, local) => Err(format!(
                "the element {local:?} is in another namespace than HTML"
            )),
        }
    }

    /// The local name of an attribute. Tea writes the HTML namespace and the
    /// engine writes none, and both mean the same attribute.
    pub fn attribute_name(&mut self) -> Result<String> {
        match self.plain_name()? {
            (0 | 3, local) => Ok(local),
            (_, local) => Err(format!("the attribute {local:?} is in a namespace")),
        }
    }

    fn plain_name(&mut self) -> Result<(u8, String)> {
        let (namespace, prefix, local) = self.expanded_name()?;
        if !prefix.is_empty() {
            return Err(format!("the name {local:?} has the prefix {prefix:?}"));
        }
        Ok((namespace, local.to_owned()))
    }

    /// A namespace, a prefix and a local name. The namespace is 0 HTML,
    /// 1 SVG, 2 MathML, 3 none or 4 a URI that follows.
    pub fn expanded_name(&mut self) -> Result<(u8, &'a str, &'a str)> {
        let namespace = self.u8()?;
        match namespace {
            0..=3 => {}
            4 if !self.string()?.is_empty() => {}
            4 => return Err("a name's namespace is an empty URI".into()),
            other => return Err(format!("unknown namespace {other}")),
        }
        let prefix = self.string()?;
        let local = self.string()?;
        if local.is_empty() {
            return Err("a name is empty".into());
        }
        Ok((namespace, prefix, local))
    }

    /// The child container of an element. HTML's template content is the only
    /// other one, and this host has no such element.
    pub fn container(&mut self) -> Result<()> {
        match self.u8()? {
            0 => Ok(()),
            other => Err(format!("unsupported child container {other}")),
        }
    }

    pub fn presence(&mut self) -> Result<Option<String>> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.str()?)),
            flag => Err(format!("unknown attribute presence {flag}")),
        }
    }
}

pub fn put_str(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}
