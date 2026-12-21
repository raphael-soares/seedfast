//! Categories and the engine settings the qBittorrent API reports.

use std::path::{Path, PathBuf};

use super::{Engine, EngineError};
use crate::store::Category;

fn invalid(why: String) -> EngineError {
    EngineError::Invalid(why)
}

/// `Games/Switch`: non-empty segments, no leading, trailing or doubled slash.
fn check_name(name: &str) -> Result<(), EngineError> {
    if name.split('/').any(str::is_empty) {
        return Err(invalid(format!("\"{name}\" is not a valid category name.")));
    }
    Ok(())
}

impl Engine {
    /// The folder new torrents go to when their category has none.
    #[must_use]
    pub fn default_dir(&self) -> &Path {
        &self.inner.default_dir
    }

    #[must_use]
    pub fn dht_enabled(&self) -> bool {
        self.inner.session.get_dht().is_some()
    }

    /// Categories the store knows with the folder each one sets, by path.
    #[must_use]
    pub fn categories_with_folders(&self) -> Vec<(String, Option<PathBuf>)> {
        self.store()
            .categories
            .iter()
            .map(|(name, category)| (name.clone(), category.folder.clone()))
            .collect()
    }

    fn folder(&self, folder: Option<PathBuf>) -> Option<PathBuf> {
        folder
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| self.inner.default_dir.join(path))
    }

    /// A relative `folder` is taken from the default download folder.
    ///
    /// # Errors
    /// The name is not a valid category path, the category exists, or the
    /// store cannot be saved.
    pub fn create_category(&self, name: &str, folder: Option<PathBuf>) -> Result<(), EngineError> {
        check_name(name)?;
        let folder = self.folder(folder);
        {
            let mut store = self.store();
            if store.categories.contains_key(name) {
                return Err(invalid(format!("The category \"{name}\" already exists.")));
            }
            store
                .categories
                .insert(name.to_owned(), Category { folder });
        }
        self.save()
    }

    /// Creates the ones that are missing and returns how many; a category
    /// that exists keeps its folder and a bad name is left out.
    pub(crate) fn add_categories(&self, categories: Vec<(String, Option<PathBuf>)>) -> usize {
        let mut added = 0;
        {
            let mut store = self.store();
            for (name, folder) in categories {
                if check_name(&name).is_err() || store.categories.contains_key(&name) {
                    continue;
                }
                let folder = self.folder(folder);
                store.categories.insert(name, Category { folder });
                added += 1;
            }
        }
        if added > 0
            && let Err(err) = self.save()
        {
            log::warn!("import: the new categories were not saved: {err}");
        }
        added
    }

    /// Creates the category when it is missing and leaves it alone otherwise.
    ///
    /// # Errors
    /// The name is not a valid category path, or the store cannot be saved.
    pub fn ensure_category(&self, name: &str) -> Result<(), EngineError> {
        if name.is_empty() || self.store().categories.contains_key(name) {
            return Ok(());
        }
        self.create_category(name, None)
    }

    /// Sets the folder of an existing category; torrents already in it stay
    /// where they are.
    ///
    /// # Errors
    /// The category does not exist, or the store cannot be saved.
    pub fn edit_category(&self, name: &str, folder: Option<PathBuf>) -> Result<(), EngineError> {
        let folder = self.folder(folder);
        {
            let mut store = self.store();
            let Some(category) = store.categories.get_mut(name) else {
                return Err(invalid(format!("The category \"{name}\" does not exist.")));
            };
            category.folder = folder;
        }
        self.save()
    }

    /// Removes the categories and the ones below them; their torrents become
    /// uncategorised.
    ///
    /// # Errors
    /// The store cannot be saved.
    pub fn remove_categories(&self, names: &[String]) -> Result<(), EngineError> {
        {
            let mut store = self.store();
            let gone = |category: &str| {
                names.iter().any(|name| {
                    category == name
                        || category
                            .strip_prefix(name.as_str())
                            .is_some_and(|rest| rest.starts_with('/'))
                })
            };
            store.categories.retain(|category, _| !gone(category));
            for entry in store.entries.values_mut() {
                if gone(&entry.category) {
                    entry.category.clear();
                }
            }
            for pending in store.pending.values_mut() {
                if gone(&pending.category) {
                    pending.category.clear();
                }
            }
        }
        self.save()
    }

    /// Renames a category and the ones below it; their torrents follow and
    /// their files stay where they are.
    ///
    /// # Errors
    /// `to` is not a valid category path, `from` does not exist, `to`
    /// exists or lies inside `from`, or the store cannot be saved.
    pub fn rename_category(&self, from: &str, to: &str) -> Result<(), EngineError> {
        check_name(to)?;
        if !self.store().rename_category(from, to) {
            return Err(invalid(format!(
                "\"{from}\" cannot become \"{to}\": the name is taken or the category is gone."
            )));
        }
        self.save()
    }
}
