//! The document version decides how to decode every member. Even an old
//! extension named "url" or "sub_group" remains inert inside an app payload.
use super::*;

#[derive(Serialize, Deserialize)]
pub(super) struct Document<G = Value> {
    version: u32,
    groups: Vec<G>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pinned: Vec<String>,
    #[serde(flatten)]
    unknown: UnknownFields,
}

// Missing is handled by Group's default. A present null is never a v3 layout.
pub(super) fn layout<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<WindowLayout>, D::Error> {
    WindowLayout::deserialize(deserializer).map(|l| (!l.windows.is_empty()).then_some(l))
}

impl Group {
    /// Once v3 reserves "layout", keep the old extension under a free inert key.
    pub(super) fn preserve_legacy_layout(&mut self) {
        if let Some(value) = self.unknown.remove("layout") {
            let mut key = String::from("legacy_layout");
            while self.unknown.contains_key(&key) {
                key.push('_');
            }
            self.unknown.insert(key, value);
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    App(Member),
    Folder {
        member_id: String,
        display_name: String,
        path: String,
        #[serde(flatten)]
        unknown: UnknownFields,
    },
    Url {
        member_id: String,
        display_name: String,
        url: String,
        #[serde(flatten)]
        unknown: UnknownFields,
    },
    SubGroup {
        group_id: String,
        #[serde(flatten)]
        unknown: UnknownFields,
    },
}

impl From<Action> for Member {
    fn from(value: Action) -> Self {
        match value {
            Action::App(app) => app,
            Action::Folder {
                member_id,
                path,
                display_name,
                unknown,
            } => Self {
                target: Target::Folder { member_id, path },
                display_name,
                unknown,
                ..Self::default()
            },
            Action::Url {
                member_id,
                url,
                display_name,
                unknown,
            } => Self {
                target: Target::Url { member_id, url },
                display_name,
                unknown,
                ..Self::default()
            },
            Action::SubGroup { group_id, unknown } => Self {
                target: Target::SubGroup { group_id },
                unknown,
                ..Self::default()
            },
        }
    }
}

impl From<Member> for Action {
    fn from(value: Member) -> Self {
        let Member {
            target,
            display_name,
            unknown,
            ..
        } = value;
        match target {
            Target::App => Self::App(Member {
                target,
                display_name,
                unknown,
                ..value
            }),
            Target::Folder { member_id, path } => Self::Folder {
                member_id,
                path,
                display_name,
                unknown,
            },
            Target::Url { member_id, url } => Self::Url {
                member_id,
                url,
                display_name,
                unknown,
            },
            Target::SubGroup { group_id } => Self::SubGroup { group_id, unknown },
        }
    }
}

impl<M> Group<M> {
    fn map_members<T, E>(
        self,
        convert: impl Fn(M) -> std::result::Result<T, E>,
    ) -> std::result::Result<Group<T>, E> {
        Ok(Group {
            id: self.id,
            name: self.name,
            aliases: self.aliases,
            layout: self.layout,
            unknown: self.unknown,
            members: self
                .members
                .into_iter()
                .map(convert)
                .collect::<std::result::Result<_, _>>()?,
        })
    }
}

impl TryFrom<Document> for Collection {
    type Error = DataError;
    fn try_from(doc: Document) -> Result<Self> {
        let decode = |value: Value| match doc.version {
            1 => super::super::decode_fields::<Member>(&value),
            2 | 3 => super::super::decode_fields::<Action>(&value).map(Member::from),
            _ => Err(invalid("unsupported group version")),
        };
        Ok(Self {
            version: doc.version,
            pinned: doc.pinned,
            unknown: doc.unknown,
            groups: doc
                .groups
                .into_iter()
                .map(|mut raw| {
                    // In v1/v2 this key can hold arbitrary data, even a valid-looking layout.
                    let legacy = if doc.version < 3 {
                        raw.as_object_mut()
                            .and_then(|object| object.remove("layout"))
                    } else {
                        None
                    };
                    let mut group: Group<Value> = super::super::decode_fields(&raw)?;
                    if let Some(value) = legacy {
                        group.unknown.insert("layout".into(), value);
                    }
                    group.map_members(decode)
                })
                .collect::<Result<_>>()?,
        })
    }
}

impl Serialize for Collection {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let encode = |member: Member| {
            if self.version == 1 {
                serde_json::to_value(member)
            } else {
                serde_json::to_value(Action::from(member))
            }
        };
        let groups = self
            .groups
            .iter()
            .cloned()
            .map(|g| g.map_members(encode))
            .collect::<serde_json::Result<_>>()
            .map_err(serde::ser::Error::custom)?;
        Document {
            version: self.version,
            groups,
            pinned: self.pinned.clone(),
            unknown: self.unknown.clone(),
        }
        .serialize(serializer)
    }
}
