//! The title's binary UI documents (`RBF0`): the prefabs its `MetaDataStore`
//! hands to the parser (`.#mt` entries). A document is a tree of elements,
//! written as a stream:
//!
//! - header `RBF0`, then `fb ff 01 00`;
//! - each node starts with a mark `u16` = `(kind << 12) | name index`; a name
//!   index equal to the count of names seen so far brings a new name right
//!   after the mark (`u16` length, then its bytes);
//! - kind 0, an element: `u32` 0, `u16` attribute count, the attributes, then
//!   its children and text up to `ff ff`;
//! - kinds 1 to 4, a value node `<x value=".."/>` without `ff ff`: 1 an
//!   `i64`, 2 `True`, 3 `False`, 4 an `f64`;
//! - an attribute: a mark of kind 6 (a string: `u16` length, bytes), or of
//!   kinds 1 to 4 as above;
//! - `fd ff`, `u32` length, bytes: an element's text (with its final NUL).
//!
//! [`decode`] and [`encode`] keep every kind as read, so a document comes
//! back byte for byte; [`Node`] gives what a patch needs to find and change
//! elements.

/// A node of the tree.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Element(Element),
    Int(String, i64),
    Bool(String, bool),
    Float(String, f64),
}

/// An element: its name, attributes, text (as stored, NUL included) and
/// children.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, Attribute)>,
    pub text: Option<Vec<u8>>,
    pub children: Vec<Node>,
}

/// An attribute's value, of the kind it was written with.
#[derive(Clone, Debug, PartialEq)]
pub enum Attribute {
    Str(String),
    Int(i64),
    Bool(bool),
    Float(f64),
}

const HEADER: &[u8; 8] = b"RBF0\xfb\xff\x01\x00";
const ELEMENT: u16 = 0;
const INT: u16 = 1;
const TRUE: u16 = 2;
const FALSE: u16 = 3;
const FLOAT: u16 = 4;
const STRING: u16 = 6;
const END: u16 = 0xffff;
const TEXT: u16 = 0xfffd;
const MOST_NAMES: usize = 0x1000;

impl Node {
    /// The node's name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Node::Element(e) => &e.name,
            Node::Int(n, _) | Node::Bool(n, _) | Node::Float(n, _) => n,
        }
    }
}

impl Element {
    /// An element with `name` and a text (stored with its final NUL).
    #[must_use]
    pub fn with_text(name: &str, text: &str) -> Element {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        Element { name: name.to_owned(), text: Some(bytes), ..Element::default() }
    }

    /// An element with `name` and `children`.
    #[must_use]
    pub fn with_children(name: &str, children: Vec<Node>) -> Element {
        Element { name: name.to_owned(), children, ..Element::default() }
    }

    /// The text, without its final NUL, when it is UTF-8.
    #[must_use]
    pub fn text_str(&self) -> Option<&str> {
        let bytes = self.text.as_deref()?;
        std::str::from_utf8(bytes.strip_suffix(&[0]).unwrap_or(bytes)).ok()
    }

    /// The first child element named `name`.
    #[must_use]
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find_map(|n| match n {
            Node::Element(e) if e.name == name => Some(e),
            _ => None,
        })
    }

    /// The first child element named `name`, to change.
    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.children.iter_mut().find_map(|n| match n {
            Node::Element(e) if e.name == name => Some(e),
            _ => None,
        })
    }
}

/// Why a document could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    NotRbf0,
    Truncated(usize),
    BadName(usize),
    BadKind(u16, usize),
    BadElement(usize),
    Trailing(usize),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotRbf0 => write!(f, "not an RBF0 document"),
            Error::Truncated(at) => write!(f, "truncated at {at:#x}"),
            Error::BadName(at) => write!(f, "a name index out of order at {at:#x}"),
            Error::BadKind(kind, at) => write!(f, "node kind {kind} at {at:#x}"),
            Error::BadElement(at) => write!(f, "an element without its zero word at {at:#x}"),
            Error::Trailing(n) => write!(f, "{n} bytes after the root"),
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    names: Vec<String>,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], Error> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or(Error::Truncated(self.at))?;
        let s = &self.bytes[self.at..end];
        self.at = end;
        Ok(s)
    }

    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().map_err(|_| Error::Truncated(self.at))?))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| Error::Truncated(self.at))?))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| Error::Truncated(self.at))?))
    }

    fn name(&mut self, index: usize) -> Result<String, Error> {
        if index == self.names.len() {
            let n = usize::from(self.u16()?);
            let name = String::from_utf8_lossy(self.take(n)?).into_owned();
            self.names.push(name);
        }
        self.names.get(index).cloned().ok_or(Error::BadName(self.at))
    }

    fn node(&mut self, mark: u16, depth: usize) -> Result<Node, Error> {
        if depth > 256 {
            return Err(Error::BadElement(self.at));
        }
        let (kind, index) = (mark >> 12, usize::from(mark & 0xfff));
        let name = self.name(index)?;
        match kind {
            INT => return Ok(Node::Int(name, self.u64()? as i64)),
            TRUE => return Ok(Node::Bool(name, true)),
            FALSE => return Ok(Node::Bool(name, false)),
            FLOAT => return Ok(Node::Float(name, f64::from_bits(self.u64()?))),
            ELEMENT => {}
            _ => return Err(Error::BadKind(kind, self.at)),
        }
        if self.u32()? != 0 {
            return Err(Error::BadElement(self.at));
        }
        let mut element = Element { name, ..Element::default() };
        for _ in 0..self.u16()? {
            let mark = self.u16()?;
            let (kind, index) = (mark >> 12, usize::from(mark & 0xfff));
            let name = self.name(index)?;
            let value = match kind {
                STRING => {
                    let n = usize::from(self.u16()?);
                    Attribute::Str(String::from_utf8_lossy(self.take(n)?).into_owned())
                }
                INT => Attribute::Int(self.u64()? as i64),
                TRUE => Attribute::Bool(true),
                FALSE => Attribute::Bool(false),
                FLOAT => Attribute::Float(f64::from_bits(self.u64()?)),
                _ => return Err(Error::BadKind(kind, self.at)),
            };
            element.attributes.push((name, value));
        }
        loop {
            match self.u16()? {
                END => return Ok(Node::Element(element)),
                TEXT => {
                    let n = self.u32()? as usize;
                    element.text = Some(self.take(n)?.to_vec());
                }
                mark => element.children.push(self.node(mark, depth + 1)?),
            }
        }
    }
}

/// Reads a document.
///
/// # Errors
/// Not `RBF0`, cut short, or a node of an unknown kind.
pub fn decode(bytes: &[u8]) -> Result<Element, Error> {
    if bytes.get(..HEADER.len()) != Some(HEADER.as_slice()) {
        return Err(Error::NotRbf0);
    }
    let mut r = Reader { bytes, at: HEADER.len(), names: Vec::new() };
    let mark = r.u16()?;
    let Node::Element(root) = r.node(mark, 0)? else {
        return Err(Error::BadKind(mark >> 12, HEADER.len()));
    };
    if r.at != bytes.len() {
        return Err(Error::Trailing(bytes.len() - r.at));
    }
    Ok(root)
}

struct Writer {
    out: Vec<u8>,
    names: Vec<String>,
}

impl Writer {
    fn node(&mut self, node: &Node) -> Option<()> {
        match node {
            Node::Int(n, v) => {
                self.name_mark(INT, n)?;
                self.out.extend(v.to_le_bytes());
            }
            Node::Bool(n, v) => self.name_mark(if *v { TRUE } else { FALSE }, n)?,
            Node::Float(n, v) => {
                self.name_mark(FLOAT, n)?;
                self.out.extend(v.to_bits().to_le_bytes());
            }
            Node::Element(e) => {
                self.name_mark(ELEMENT, &e.name)?;
                self.out.extend(0u32.to_le_bytes());
                self.out.extend(u16::try_from(e.attributes.len()).ok()?.to_le_bytes());
                for (name, value) in &e.attributes {
                    match value {
                        Attribute::Str(s) => {
                            self.name_mark(STRING, name)?;
                            self.out.extend(u16::try_from(s.len()).ok()?.to_le_bytes());
                            self.out.extend(s.as_bytes());
                        }
                        Attribute::Int(v) => {
                            self.name_mark(INT, name)?;
                            self.out.extend(v.to_le_bytes());
                        }
                        Attribute::Bool(v) => self.name_mark(if *v { TRUE } else { FALSE }, name)?,
                        Attribute::Float(v) => {
                            self.name_mark(FLOAT, name)?;
                            self.out.extend(v.to_bits().to_le_bytes());
                        }
                    }
                }
                if let Some(text) = &e.text {
                    self.out.extend(TEXT.to_le_bytes());
                    self.out.extend(u32::try_from(text.len()).ok()?.to_le_bytes());
                    self.out.extend(text);
                }
                for child in &e.children {
                    self.node(child)?;
                }
                self.out.extend(END.to_le_bytes());
            }
        }
        Some(())
    }

    /// The mark of a node or attribute named `name`, the name itself after it
    /// the first time it is written.
    fn name_mark(&mut self, kind: u16, name: &str) -> Option<()> {
        let (index, new) = match self.names.iter().position(|n| n == name) {
            Some(i) => (i, false),
            None => {
                self.names.push(name.to_owned());
                (self.names.len() - 1, true)
            }
        };
        if index >= MOST_NAMES {
            return None;
        }
        self.out.extend(((kind << 12) | index as u16).to_le_bytes());
        if new {
            let bytes = name.as_bytes();
            self.out.extend(u16::try_from(bytes.len()).ok()?.to_le_bytes());
            self.out.extend(bytes);
        }
        Some(())
    }
}

/// Writes a document; `None` when it has more than 4096 names or a string
/// longer than the format holds.
#[must_use]
pub fn encode(root: &Element) -> Option<Vec<u8>> {
    let mut w = Writer { out: HEADER.to_vec(), names: Vec::new() };
    w.node(&Node::Element(root.clone()))?;
    Some(w.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document with every kind: elements with text, children and
    /// attributes of each kind, value nodes, and a name used twice.
    fn sample() -> Element {
        let mut root = Element::with_children(
            "Prefab",
            vec![
                Node::Element(Element::with_text("Id", "menu/list/item")),
                Node::Int("column".into(), 3),
                Node::Bool("IsRichText".into(), true),
                Node::Bool("Visible".into(), false),
                Node::Float("Alpha".into(), 0.5),
            ],
        );
        let mut item = Element::with_children("Item", vec![Node::Element(Element::with_text("Name", "TXT_Value"))]);
        item.attributes = vec![
            ("type".into(), Attribute::Str("UIText".into())),
            ("order".into(), Attribute::Int(-2)),
            ("on".into(), Attribute::Bool(true)),
            ("scale".into(), Attribute::Float(1.25)),
        ];
        root.children.push(Node::Element(item));
        root.children.push(Node::Element(Element::with_text("Name", "TXT_Label")));
        root
    }

    #[test]
    fn a_document_comes_back_as_written() {
        let root = sample();
        let bytes = encode(&root).unwrap();
        assert_eq!(&bytes[..8], b"RBF0\xfb\xff\x01\x00");
        let again = decode(&bytes).unwrap();
        assert_eq!(again, root);
        assert_eq!(encode(&again).unwrap(), bytes);
    }

    #[test]
    fn a_name_is_written_once_then_by_its_index() {
        let bytes = encode(&sample()).unwrap();
        let count = bytes.windows(4).filter(|w| *w == b"Name").count();
        assert_eq!(count, 1);
        // "Name" is the 12th name met (index 11): its first element carries the
        // name after the mark, the second is the mark then the zero word.
        let second = [11u16.to_le_bytes().as_slice(), &0u32.to_le_bytes()].concat();
        assert_eq!(bytes.windows(second.len()).filter(|w| *w == second.as_slice()).count(), 1);
    }

    #[test]
    fn texts_and_lookups() {
        let root = sample();
        assert_eq!(root.child("Id").and_then(Element::text_str), Some("menu/list/item"));
        assert_eq!(root.child("Item").and_then(|i| i.child("Name")).and_then(Element::text_str), Some("TXT_Value"));
        assert!(root.child("Missing").is_none());
        assert_eq!(root.children[1].name(), "column");
    }

    #[test]
    fn bad_documents_are_refused() {
        assert_eq!(decode(b"XML0\xfb\xff\x01\x00"), Err(Error::NotRbf0));
        let bytes = encode(&sample()).unwrap();
        assert!(matches!(decode(&bytes[..bytes.len() - 1]), Err(Error::Truncated(_))));
        let mut more = bytes.clone();
        more.push(0);
        assert_eq!(decode(&more), Err(Error::Trailing(1)));
        // A first node that names an index not met yet.
        assert!(matches!(decode(b"RBF0\xfb\xff\x01\x00\x05\x00"), Err(Error::BadName(_))));
        // An unknown kind (7).
        assert!(matches!(decode(b"RBF0\xfb\xff\x01\x00\x00\x70\x01\x00a"), Err(Error::BadKind(7, _))));
    }
}
