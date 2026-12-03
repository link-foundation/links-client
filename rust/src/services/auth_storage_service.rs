//! AuthStorageService - users, tokens and passwords stored with clink.
//!
//! Link schema (names, not numbers; the markers come from `types.lino`):
//! - users: `(user_42: user user_42)`, an instance of the `user` marker;
//! - tokens: `(token_7: token token_7)` and `(token_7 user_42)`, the token
//!   belongs to the user;
//! - passwords: `(pwd_9: password pwd_9)` and `(pwd_9 user_42)`.
//!
//! The entity data is kept in JSON files:
//! - `<data dir>/users/<userId>.json`
//! - `<data dir>/tokens/<tokenId>.json`
//! - `<data dir>/passwords/<passwordId>.json`

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tracing::{info, warn};

use super::data_files;
use super::link_db_service::{instances_of, LinkDBError, LinkDBService, NewLink};
use crate::references::Reference;
use crate::types::{PASSWORD_TYPE, TOKEN_TYPE, USER_TYPE};

/// Default directory of `auth.links` and the entity JSON files.
pub const DEFAULT_AUTH_DATA_DIR: &str = "data/auth-data";

/// File name of the link database inside the data directory.
pub const AUTH_DB_FILE: &str = "auth.links";

/// Errors of [`AuthStorageService`].
#[derive(Debug, Error)]
pub enum AuthStorageError {
    /// The link database refused or failed the operation
    #[error(transparent)]
    LinkDB(#[from] LinkDBError),

    /// The user does not exist
    #[error("User {0} not found")]
    UserNotFound(Reference),

    /// Entity data that is not a JSON object
    #[error("Invalid data: {0}")]
    InvalidData(String),

    /// The system random number generator failed
    #[error("Random number generator failed: {0}")]
    Random(String),

    /// Reading or writing a data file failed
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// A data file is not valid JSON
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// The kinds of stored entities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    User,
    Token,
    Password,
}

impl Kind {
    /// The type marker of the kind.
    const fn type_name(self) -> &'static str {
        match self {
            Self::User => USER_TYPE,
            Self::Token => TOKEN_TYPE,
            Self::Password => PASSWORD_TYPE,
        }
    }

    /// Prefix of generated ids.
    const fn prefix(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Token => "token",
            Self::Password => "pwd",
        }
    }

    /// Field that holds the id in the stored data.
    const fn id_field(self) -> &'static str {
        match self {
            Self::User => "userId",
            Self::Token => "tokenId",
            Self::Password => "passwordId",
        }
    }

    /// Sub-directory of the data files.
    const fn directory(self) -> &'static str {
        match self {
            Self::User => "users",
            Self::Token => "tokens",
            Self::Password => "passwords",
        }
    }
}

/// Links and data files of one kind of entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityCount {
    /// Instances of the type marker in the database
    pub links: usize,
    /// Data files
    pub files: usize,
}

/// Counts reported by [`AuthStorageService::get_statistics`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthStatistics {
    /// All links in the database (type markers and relations included)
    pub total_links: usize,
    /// Users
    pub users: EntityCount,
    /// Tokens
    pub tokens: EntityCount,
    /// Passwords
    pub passwords: EntityCount,
}

/// `AuthStorageService` - Store authentication data using link-cli.
///
/// clink stores the entities and the relations between them; the entity
/// data is kept in JSON files. A data file is written only once clink
/// accepted the links, so a refused entity leaves no file behind.
#[derive(Debug)]
pub struct AuthStorageService {
    db: LinkDBService,
    data_dir: PathBuf,
}

impl AuthStorageService {
    /// A service that keeps `auth.links` and the data files in `data_dir`
    /// (default `data/auth-data`).
    pub fn new(data_dir: Option<PathBuf>) -> Result<Self, AuthStorageError> {
        let data_dir = data_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_AUTH_DATA_DIR));
        let db = LinkDBService::new(Some(data_dir.join(AUTH_DB_FILE)));
        Self::from_db(db, data_dir)
    }

    /// A service on an existing link database that keeps the data files in
    /// `data_dir`. Fails when its types file does not define the `user`,
    /// `token` and `password` markers.
    pub fn from_db(
        db: LinkDBService,
        data_dir: impl Into<PathBuf>,
    ) -> Result<Self, AuthStorageError> {
        db.require_types(&[USER_TYPE, TOKEN_TYPE, PASSWORD_TYPE])?;
        Ok(Self {
            db,
            data_dir: data_dir.into(),
        })
    }

    /// The link database.
    pub const fn db(&self) -> &LinkDBService {
        &self.db
    }

    /// The data directory.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The directory of the user data files.
    pub fn users_dir(&self) -> PathBuf {
        self.dir(Kind::User)
    }

    /// The directory of the token data files.
    pub fn tokens_dir(&self) -> PathBuf {
        self.dir(Kind::Token)
    }

    /// The directory of the password data files.
    pub fn passwords_dir(&self) -> PathBuf {
        self.dir(Kind::Password)
    }

    fn dir(&self, kind: Kind) -> PathBuf {
        self.data_dir.join(kind.directory())
    }

    /// A unique id, used as the link name: `<prefix>_<number>`, or just the
    /// number for an empty prefix. Random bytes keep two equal requests in
    /// the same millisecond apart: creating a named link that already
    /// exists is a no-op, so they would share one entity otherwise.
    pub fn generate_id(content: &Value, prefix: &str) -> Result<String, AuthStorageError> {
        let mut random = [0_u8; 8];
        getrandom::fill(&mut random)
            .map_err(|error| AuthStorageError::Random(error.to_string()))?;
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let mut text = format!("{content}{millis}");
        for byte in random {
            let _ = write!(text, "{byte:02x}");
        }
        // The first 12 hex digits of the hash, like the JavaScript package
        let number = Sha256::digest(text.as_bytes())[..6]
            .iter()
            .fold(0_u64, |acc, byte| (acc << 8) | u64::from(*byte));
        Ok(if prefix.is_empty() {
            number.to_string()
        } else {
            format!("{prefix}_{number}")
        })
    }

    async fn load(
        &self,
        kind: Kind,
        id: impl Into<Reference>,
    ) -> Result<Option<Value>, AuthStorageError> {
        data_files::load_json(&self.dir(kind), &id.into()).await
    }

    async fn remove_file(&self, kind: Kind, id: &Reference) {
        match data_files::remove_json(&self.dir(kind), id).await {
            Ok(_) => info!(id = %id, kind = kind.type_name(), "Entity data file deleted"),
            Err(error) => {
                warn!(id = %id, kind = kind.type_name(), %error, "Failed to delete entity data file");
            }
        }
    }

    /// Whether `id` names an instance of the kind, `(id: type id)`.
    async fn is_instance(&self, kind: Kind, id: &Reference) -> Result<bool, AuthStorageError> {
        Ok(self.db.read_link(id).await?.is_some_and(|link| {
            &link.id == id && link.source == kind.type_name() && link.target == link.id
        }))
    }

    /// Store an instance `(id: type id)` and, when owned, the relation
    /// `(id owner)`. The owner must be a user.
    async fn store_entity(
        &self,
        kind: Kind,
        id: &str,
        owner: Option<&Reference>,
    ) -> Result<(), AuthStorageError> {
        self.db.ensure_types(false).await?;
        if let Some(owner) = owner {
            if !self.is_instance(Kind::User, owner).await? {
                return Err(AuthStorageError::UserNotFound(owner.clone()));
            }
        }
        let mut links = vec![NewLink::named(id, kind.type_name(), id)];
        if let Some(owner) = owner {
            links.push(NewLink::anonymous(id, owner.clone()));
        }
        self.db.create_links(&links, None).await?;
        Ok(())
    }

    /// Create an entity with a generated id.
    async fn create_entity(
        &self,
        kind: Kind,
        data: &Value,
        owner: Option<Reference>,
    ) -> Result<Value, AuthStorageError> {
        let id = Self::generate_id(data, kind.prefix())?;
        self.create_entity_as(kind, id, data, owner).await
    }

    /// Create an entity: the links first, then the data file
    /// `{...data, <kind>Id, userId (when owned), createdAt}`.
    async fn create_entity_as(
        &self,
        kind: Kind,
        id: String,
        data: &Value,
        owner: Option<Reference>,
    ) -> Result<Value, AuthStorageError> {
        let Value::Object(fields) = data else {
            return Err(AuthStorageError::InvalidData(format!(
                "{} data must be a JSON object",
                kind.type_name()
            )));
        };
        let mut stored = fields.clone();
        stored.insert(kind.id_field().to_string(), Value::String(id.clone()));
        if let Some(owner) = &owner {
            stored.insert("userId".to_string(), owner.to_json());
        }
        stored.insert(
            "createdAt".to_string(),
            Value::String(data_files::iso_timestamp()),
        );
        let stored = Value::Object(stored);

        self.store_entity(kind, &id, owner.as_ref()).await?;
        let reference = Reference::from(&id);
        if let Err(error) = data_files::save_json(&self.dir(kind), &reference, &stored).await {
            warn!(id, %error, "Failed to write entity data, removing its links");
            // Report the write error even when the cleanup fails as well
            if let Err(cleanup) = self.delete_entity(&reference).await {
                warn!(id, error = %cleanup, "Failed to remove the links of the entity");
            }
            return Err(error.into());
        }
        info!(
            id,
            ?owner,
            kind = kind.type_name(),
            "Entity created in link database"
        );
        Ok(stored)
    }

    /// Delete an entity link and the relations that refer to it.
    async fn delete_entity(&self, id: &Reference) -> Result<(), AuthStorageError> {
        // clink deletes the links that refer to a deleted link; sweep any left
        self.db.delete_link(id).await?;
        let leftovers: Vec<Reference> = self
            .db
            .read_all_links()
            .await?
            .into_iter()
            .filter(|link| &link.source == id || &link.target == id)
            .map(|link| link.id)
            .collect();
        for link in leftovers {
            self.db.delete_link(link).await?;
        }
        Ok(())
    }

    /// Delete an instance of the kind and its data file. Anything else (a
    /// type marker, an instance of another kind, a missing name) is left
    /// alone and false is returned.
    async fn delete_instance(&self, kind: Kind, id: &Reference) -> Result<bool, AuthStorageError> {
        if !self.is_instance(kind, id).await? {
            return Ok(false);
        }
        self.delete_entity(id).await?;
        self.remove_file(kind, id).await;
        Ok(true)
    }

    /// Names of the instances of the kind that belong to `owner`.
    async fn owned_by(
        &self,
        kind: Kind,
        owner: &Reference,
    ) -> Result<Vec<Reference>, AuthStorageError> {
        let links = self.db.read_all_links().await?;
        let instances: HashSet<Reference> = instances_of(kind.type_name(), &links)
            .into_iter()
            .map(|link| link.id)
            .collect();
        Ok(links
            .into_iter()
            .filter(|link| {
                &link.target == owner && instances.contains(&link.source) && link.id != link.source
            })
            .map(|link| link.source)
            .collect())
    }

    /// Data of the instances, skipping those without a data file.
    async fn load_all(
        &self,
        kind: Kind,
        ids: Vec<Reference>,
    ) -> Result<Vec<Value>, AuthStorageError> {
        let mut entities = Vec::new();
        for id in ids {
            if let Some(data) = self.load(kind, id).await? {
                entities.push(data);
            }
        }
        Ok(entities)
    }

    // ==================== USER OPERATIONS ====================

    /// Create a user, `(userId: user userId)`. `user_data` (username,
    /// email, profile, ...) must be a JSON object.
    ///
    /// Returns the stored data with `userId` and `createdAt`.
    pub async fn create_user(&self, user_data: &Value) -> Result<Value, AuthStorageError> {
        self.create_entity(Kind::User, user_data, None).await
    }

    /// The data of a user; None if there is none.
    pub async fn get_user(
        &self,
        user_id: impl Into<Reference>,
    ) -> Result<Option<Value>, AuthStorageError> {
        self.load(Kind::User, user_id).await
    }

    /// All users: one entry per `user` instance in the link database.
    pub async fn get_all_users(&self) -> Result<Vec<Value>, AuthStorageError> {
        let ids = self
            .db
            .get_instances(USER_TYPE)
            .await?
            .into_iter()
            .map(|link| link.id)
            .collect();
        self.load_all(Kind::User, ids).await
    }

    /// Merge `updates` (a JSON object) into the user data. `userId` is kept
    /// and `updatedAt` is set.
    pub async fn update_user(
        &self,
        user_id: impl Into<Reference>,
        updates: &Value,
    ) -> Result<Value, AuthStorageError> {
        let user_id = user_id.into();
        let Value::Object(updates) = updates else {
            return Err(AuthStorageError::InvalidData(
                "user updates must be a JSON object".to_string(),
            ));
        };
        let Some(existing) = self.load(Kind::User, &user_id).await? else {
            return Err(AuthStorageError::UserNotFound(user_id));
        };
        let mut merged = match existing {
            Value::Object(fields) => fields,
            other => Map::from_iter([("data".to_string(), other)]),
        };
        merged.extend(updates.clone());
        merged.insert("userId".to_string(), user_id.to_json());
        merged.insert(
            "updatedAt".to_string(),
            Value::String(data_files::iso_timestamp()),
        );
        let user = Value::Object(merged);
        data_files::save_json(&self.users_dir(), &user_id, &user).await?;
        info!(user_id = %user_id, "User updated");
        Ok(user)
    }

    /// Delete a user with its tokens and passwords.
    ///
    /// Returns false, and deletes nothing, when `user_id` is not a user (a
    /// type marker such as `user` or `type`, a token, a missing name).
    pub async fn delete_user(
        &self,
        user_id: impl Into<Reference>,
    ) -> Result<bool, AuthStorageError> {
        let user_id = user_id.into();
        if !self.is_instance(Kind::User, &user_id).await? {
            return Ok(false);
        }
        for token_id in self.owned_by(Kind::Token, &user_id).await? {
            self.delete_instance(Kind::Token, &token_id).await?;
        }
        for password_id in self.owned_by(Kind::Password, &user_id).await? {
            self.delete_instance(Kind::Password, &password_id).await?;
        }
        self.delete_instance(Kind::User, &user_id).await
    }

    // ==================== TOKEN OPERATIONS ====================

    /// Create a token for a user: `(tokenId: token tokenId)` and
    /// `(tokenId userId)`. `token_data` (apiKey, permissions, expiresAt,
    /// ...) must be a JSON object. Fails when `user_id` is not a user.
    ///
    /// Returns the stored data with `tokenId`, `userId` and `createdAt`.
    pub async fn create_token(
        &self,
        user_id: impl Into<Reference>,
        token_data: &Value,
    ) -> Result<Value, AuthStorageError> {
        self.create_entity(Kind::Token, token_data, Some(user_id.into()))
            .await
    }

    /// The data of a token; None if there is none.
    pub async fn get_token(
        &self,
        token_id: impl Into<Reference>,
    ) -> Result<Option<Value>, AuthStorageError> {
        self.load(Kind::Token, token_id).await
    }

    /// The tokens linked to a user by `(tokenId userId)`.
    pub async fn get_user_tokens(
        &self,
        user_id: impl Into<Reference>,
    ) -> Result<Vec<Value>, AuthStorageError> {
        let ids = self.owned_by(Kind::Token, &user_id.into()).await?;
        self.load_all(Kind::Token, ids).await
    }

    /// Delete a token. Returns false, and deletes nothing, when `token_id`
    /// is not a token.
    pub async fn delete_token(
        &self,
        token_id: impl Into<Reference>,
    ) -> Result<bool, AuthStorageError> {
        self.delete_instance(Kind::Token, &token_id.into()).await
    }

    // ==================== PASSWORD OPERATIONS ====================

    /// Create or replace the password of a user:
    /// `(passwordId: password passwordId)` and `(passwordId userId)`.
    /// `password_data` (hash, salt, algorithm) must be a JSON object.
    ///
    /// The new password is stored first and the old ones are deleted
    /// afterwards, so a refused password leaves the old one in place.
    pub async fn set_password(
        &self,
        user_id: impl Into<Reference>,
        password_data: &Value,
    ) -> Result<Value, AuthStorageError> {
        let user_id = user_id.into();
        let previous = self.owned_by(Kind::Password, &user_id).await?;
        let stored = self
            .create_entity(Kind::Password, password_data, Some(user_id))
            .await?;
        for password_id in previous {
            self.delete_instance(Kind::Password, &password_id).await?;
        }
        Ok(stored)
    }

    /// The password of a user (there should only be one).
    pub async fn get_user_password(
        &self,
        user_id: impl Into<Reference>,
    ) -> Result<Option<Value>, AuthStorageError> {
        Ok(self.get_user_passwords(user_id).await?.into_iter().next())
    }

    /// All passwords linked to a user by `(passwordId userId)`.
    pub async fn get_user_passwords(
        &self,
        user_id: impl Into<Reference>,
    ) -> Result<Vec<Value>, AuthStorageError> {
        let ids = self.owned_by(Kind::Password, &user_id.into()).await?;
        self.load_all(Kind::Password, ids).await
    }

    /// Delete a password. Returns false, and deletes nothing, when
    /// `password_id` is not a password.
    pub async fn delete_password(
        &self,
        password_id: impl Into<Reference>,
    ) -> Result<bool, AuthStorageError> {
        self.delete_instance(Kind::Password, &password_id.into())
            .await
    }

    // ==================== STATISTICS & UTILITIES ====================

    /// Statistics about the stored authentication data.
    pub async fn get_statistics(&self) -> Result<AuthStatistics, AuthStorageError> {
        let links = self.db.read_all_links().await?;
        let mut counts = Vec::with_capacity(3);
        for kind in [Kind::User, Kind::Token, Kind::Password] {
            counts.push(EntityCount {
                links: instances_of(kind.type_name(), &links).len(),
                files: data_files::count_json_files(&self.dir(kind)).await?,
            });
        }
        Ok(AuthStatistics {
            total_links: links.len(),
            users: counts[0],
            tokens: counts[1],
            passwords: counts[2],
        })
    }

    /// Clear all authentication data: the database (type markers included)
    /// and the data files. Irreversible.
    pub async fn clear_all_auth_data(&self) -> Result<bool, AuthStorageError> {
        warn!("Clearing ALL authentication data - this is irreversible!");
        self.db.clear_database().await?;
        for kind in [Kind::User, Kind::Token, Kind::Password] {
            let dir = self.dir(kind);
            if let Err(error) = data_files::clear_json_files(&dir).await {
                warn!(dir = %dir.display(), %error, "Failed to clear auth data directory");
            }
        }
        Ok(true)
    }

    /// Find a user by a field of its data (scans all users).
    async fn find_user_by(
        &self,
        field: &str,
        value: &str,
    ) -> Result<Option<Value>, AuthStorageError> {
        Ok(self
            .get_all_users()
            .await?
            .into_iter()
            .find(|user| user.get(field).and_then(Value::as_str) == Some(value)))
    }

    /// Find a user by username (scans all users).
    pub async fn find_user_by_username(
        &self,
        username: &str,
    ) -> Result<Option<Value>, AuthStorageError> {
        self.find_user_by("username", username).await
    }

    /// Find a user by email (scans all users).
    pub async fn find_user_by_email(&self, email: &str) -> Result<Option<Value>, AuthStorageError> {
        self.find_user_by("email", email).await
    }

    /// Find a token by API key (scans all tokens).
    pub async fn find_token_by_api_key(
        &self,
        api_key: &str,
    ) -> Result<Option<Value>, AuthStorageError> {
        for link in self.db.get_instances(TOKEN_TYPE).await? {
            if let Some(token) = self.load(Kind::Token, link.id).await? {
                if token.get("apiKey").and_then(Value::as_str) == Some(api_key) {
                    return Ok(Some(token));
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn service(dir: &Path) -> AuthStorageService {
        AuthStorageService::from_db(LinkDBService::in_memory(), dir).unwrap()
    }

    #[test]
    fn generates_prefixed_ids_from_twelve_hex_digits() {
        let content = json!({ "username": "alice" });
        let id = AuthStorageService::generate_id(&content, "user").unwrap();
        let number = id.strip_prefix("user_").unwrap();
        assert!(number.parse::<u64>().unwrap() < 1 << 48, "{id}");
        let bare = AuthStorageService::generate_id(&content, "").unwrap();
        assert!(bare.parse::<u64>().is_ok(), "{bare}");
        // Equal requests in the same millisecond still get different ids
        let ids: HashSet<String> = (0..20)
            .map(|_| AuthStorageService::generate_id(&content, "user").unwrap())
            .collect();
        assert_eq!(ids.len(), 20);
    }

    #[tokio::test]
    async fn a_refused_user_leaves_no_data_file() {
        let dir = tempfile::tempdir().unwrap();
        let auth = service(dir.path());
        auth.db().ensure_types(false).await.unwrap();
        // The name is already used by another pair
        auth.db()
            .create_named_link("clash", USER_TYPE, TOKEN_TYPE)
            .await
            .unwrap();
        let links = auth.db().read_all_links().await.unwrap();

        let error = auth
            .create_entity_as(Kind::User, "clash".to_string(), &json!({ "a": 1 }), None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("clash"), "{error}");
        assert_eq!(auth.db().read_all_links().await.unwrap(), links);
        assert!(!auth.users_dir().exists());
    }

    #[tokio::test]
    async fn refuses_data_that_is_not_an_object() {
        let dir = tempfile::tempdir().unwrap();
        let auth = service(dir.path());
        let error = auth.create_user(&json!("alice")).await.unwrap_err();
        assert!(matches!(error, AuthStorageError::InvalidData(_)), "{error}");
        assert_eq!(auth.db().read_all_links().await.unwrap(), Vec::new());
    }

    #[test]
    fn refuses_a_types_file_without_the_password_marker() {
        let dir = tempfile::tempdir().unwrap();
        let types = dir.path().join("types.lino");
        std::fs::write(
            &types,
            "type: type type\nuser: type user\ntoken: type token\n",
        )
        .unwrap();
        let db = LinkDBService::in_memory().with_types_file(&types).unwrap();
        let error = AuthStorageService::from_db(db, dir.path()).unwrap_err();
        assert!(error.to_string().contains(PASSWORD_TYPE), "{error}");
    }
}
