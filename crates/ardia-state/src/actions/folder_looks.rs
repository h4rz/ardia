use std::sync::Arc;

use serde_json::{Map, Value};

use super::Tx;
use super::changes::Topics;
use crate::bookmarks::{BOOKMARK_CONTAINERS, BookmarkContainer, MAX_BOOKMARK_DEPTH};
use crate::groups::{FOLDER_LOOKS, FolderLook, GroupColor};
use crate::ids::{BookmarkId, ContainerId, ProfileId};
use crate::state::BrowserState;

impl BrowserState {
    pub fn bookmark_container(
        &self,
        profile: &ProfileId,
        bookmark: &BookmarkId,
    ) -> BookmarkContainer {
        self.resolve_bookmark_container(profile, bookmark, MAX_BOOKMARK_DEPTH)
            .unwrap_or(BookmarkContainer::Default)
    }

    pub fn own_bookmark_container(
        &self,
        profile: &ProfileId,
        bookmark: &BookmarkId,
    ) -> Option<BookmarkContainer> {
        self.resolve_bookmark_container(profile, bookmark, 0)
    }

    fn resolve_bookmark_container(
        &self,
        profile: &ProfileId,
        bookmark: &BookmarkId,
        max_depth: usize,
    ) -> Option<BookmarkContainer> {
        let rows = self.persisted.extra.get(BOOKMARK_CONTAINERS)?.as_object()?;
        let tree = self.bookmarks_of(profile)?;
        let mut current = tree.get(bookmark.as_str())?;
        let owner = self.profiles.get(profile);
        for _ in 0..=max_depth {
            if let Some(row) = rows.get(current.id().as_str())
                && row.get("engine").and_then(Value::as_str) == Some(tree.engine_profile.as_str())
                && let Some(container) = row.get("container")
            {
                if container.is_null() {
                    return Some(BookmarkContainer::Default);
                }
                if let Some(id) = container.as_str() {
                    let id = ContainerId::new(id);
                    return Some(if owner.is_some_and(|p| p.container(&id).is_some()) {
                        BookmarkContainer::In(id)
                    } else {
                        BookmarkContainer::Missing(id)
                    });
                }
            }
            current = tree.get(current.parent()?.as_str())?;
        }
        None
    }

    fn folder_look_rows(&self) -> Option<&Map<String, Value>> {
        self.persisted.extra.get(FOLDER_LOOKS)?.as_object()
    }

    pub fn folder_look(&self, folder: &BookmarkId) -> Option<FolderLook> {
        let row = self.folder_look_rows()?.get(folder.as_str())?.as_object()?;
        FolderLook::new(
            row.get("icon").and_then(Value::as_str).map(str::to_owned),
            row.get("color")
                .and_then(Value::as_str)
                .and_then(GroupColor::from_key),
        )
    }

    pub fn folder_looks_of<'a>(
        &self,
        folders: impl IntoIterator<Item = &'a BookmarkId>,
    ) -> Vec<(BookmarkId, FolderLook)> {
        folders
            .into_iter()
            .filter_map(|folder| Some((folder.clone(), self.folder_look(folder)?)))
            .collect()
    }

    pub fn orphaned_folder_looks(&self, engine: &str) -> Vec<BookmarkId> {
        let tree = self.bookmarks.get(engine);
        self.folder_look_rows()
            .into_iter()
            .flatten()
            .filter(|(_, row)| row.get("engine").and_then(Value::as_str) == Some(engine))
            .filter(|(folder, _)| tree.is_none_or(|t| t.get(folder).is_none()))
            .map(|(folder, _)| BookmarkId::new(folder))
            .collect()
    }

    fn engine_holding(&self, folder: &BookmarkId) -> Option<&str> {
        self.bookmarks
            .iter()
            .find(|(_, tree)| tree.get(folder.as_str()).is_some())
            .map(|(engine, _)| engine.as_str())
    }
}

impl Tx<'_> {
    fn bookmark_table(&mut self, key: &str) -> Option<&mut Map<String, Value>> {
        let extra = &mut Arc::make_mut(&mut self.s.persisted).extra;
        let table = extra
            .entry(key.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !table.is_object() {
            *table = Value::Object(Map::new());
        }
        table.as_object_mut()
    }

    pub(super) fn set_bookmark_container(
        &mut self,
        profile: &ProfileId,
        bookmark: &BookmarkId,
        container: Option<Option<ContainerId>>,
    ) {
        let Some(tree) = self
            .s
            .bookmarks_of(profile)
            .filter(|tree| tree.get(bookmark.as_str()).is_some())
        else {
            return;
        };
        if let Some(container) = container {
            let engine = &tree.engine_profile;
            let row = serde_json::json!({"container": container, "engine": engine});
            if let Some(table) = self.bookmark_table(BOOKMARK_CONTAINERS) {
                table.insert(bookmark.to_string(), row);
            }
        } else {
            if self.s.own_bookmark_container(profile, bookmark).is_none() {
                return;
            }
            if let Some(table) = self.bookmark_table(BOOKMARK_CONTAINERS) {
                table.remove(bookmark.as_str());
            }
        }
        self.out.changes.note(Topics::BOOKKEEPING, false);
    }

    pub(super) fn remember_folder_looks(&mut self, looks: Vec<(BookmarkId, FolderLook)>) {
        let looks: Vec<_> = looks
            .into_iter()
            .filter_map(|(folder, look)| {
                let engine = self.s.engine_holding(&folder)?.to_owned();
                Some((folder, look, engine))
            })
            .collect();
        if looks.is_empty() {
            return;
        }
        let Some(table) = self.bookmark_table(FOLDER_LOOKS) else {
            return;
        };
        for (folder, look, engine) in looks {
            let mut row = Map::new();
            row.insert("icon".into(), look.icon.map_or(Value::Null, Value::String));
            row.insert(
                "color".into(),
                look.color
                    .map_or(Value::Null, |color| Value::from(color.key())),
            );
            row.insert("engine".into(), Value::String(engine));
            table.insert(folder.as_str().to_owned(), Value::Object(row));
        }
        self.out.changes.note(Topics::BOOKKEEPING, false);
    }

    pub(super) fn forget_folder_looks(&mut self, engine: &str, folders: &[BookmarkId]) {
        let tree = self.s.bookmarks.get(engine);
        let Some(Value::Object(table)) = self.s.persisted.extra.get(FOLDER_LOOKS) else {
            return;
        };
        let doomed: Vec<String> = folders
            .iter()
            .filter(|folder| tree.is_none_or(|t| t.get(folder.as_str()).is_none()))
            .filter(|folder| {
                table
                    .get(folder.as_str())
                    .and_then(|row| row.get("engine"))
                    .and_then(Value::as_str)
                    == Some(engine)
            })
            .map(|folder| folder.as_str().to_owned())
            .collect();
        if doomed.is_empty() {
            return;
        }
        let extra = &mut Arc::make_mut(&mut self.s.persisted).extra;
        if let Some(Value::Object(table)) = extra.get_mut(FOLDER_LOOKS) {
            for folder in &doomed {
                table.remove(folder);
            }
        }
        self.out.changes.note(Topics::BOOKKEEPING, false);
    }
}
