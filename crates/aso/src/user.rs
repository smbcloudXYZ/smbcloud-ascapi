use async_trait::async_trait;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use smbcloud_ascapi_core::jsonapi::{
    CreateBody, CreateData, Document, Resource, ResourceId, ToMany,
};
use smbcloud_ascapi_core::{Client, Error, Result};

pub const INVITATION_TYPE: &str = "userInvitations";

/// A team role. Only the ones that make sense to hand to an outside
/// developer are listed first; the rest exist so `users list` can read every
/// member of a real team without failing to deserialize.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum UserRole {
    Developer,
    AppManager,
    Marketing,
    CustomerSupport,
    Sales,
    Technical,
    ReadOnly,
    Admin,
    Finance,
    AccountHolder,
    AccessToReports,
    CreateApps,
    CloudManagedDeveloperId,
    CloudManagedAppDistribution,
    GenerateIndividualKeys,
    /// Any role Apple adds later.
    #[serde(other)]
    Other,
}

impl UserRole {
    /// Roles Apple always grants on every app. Combining one of these with
    /// a visible-apps list is rejected by the API, so the invite is refused
    /// here first with a message that names the role, instead of Apple's
    /// generic 409.
    pub fn always_sees_all_apps(self) -> bool {
        matches!(
            self,
            UserRole::Admin
                | UserRole::Finance
                | UserRole::AccountHolder
                | UserRole::AccessToReports
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserAttributes {
    pub username: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    #[serde(default)]
    pub roles: Vec<UserRole>,
    pub all_apps_visible: Option<bool>,
    pub provisioning_allowed: Option<bool>,
}

pub type User = Resource<UserAttributes>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInvitationAttributes {
    pub email: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    #[serde(default)]
    pub roles: Vec<UserRole>,
    pub all_apps_visible: Option<bool>,
    pub provisioning_allowed: Option<bool>,
    pub expiration_date: Option<String>,
}

pub type UserInvitation = Resource<UserInvitationAttributes>;

/// What to send for a new invitation. Defaults should be least-privilege:
/// specific apps, no certificate access. [`InviteRequest::into_body`]
/// enforces the app-scope rules.
#[derive(Debug, Clone)]
pub struct InviteRequest {
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub roles: Vec<UserRole>,
    pub app_ids: Vec<String>,
    pub all_apps: bool,
    pub provisioning_allowed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteAttributes {
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub roles: Vec<UserRole>,
    pub all_apps_visible: bool,
    pub provisioning_allowed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteRelationships {
    pub visible_apps: ToMany,
}

pub type InviteBody = CreateBody<InviteAttributes, InviteRelationships>;

impl InviteRequest {
    /// Check the request and build the exact body Apple will receive.
    ///
    /// Refuses, with a reason: no roles, an empty app list while
    /// `all_apps` is off (Apple would invite someone who sees nothing, or
    /// quietly default to all apps depending on the role), `all_apps` mixed
    /// with explicit apps, and an always-all-apps role combined with a
    /// scoped list.
    pub fn into_body(self) -> Result<InviteBody> {
        if self.roles.is_empty() {
            return Err(Error::InvalidInput("choose at least one role".into()));
        }
        if self.all_apps && !self.app_ids.is_empty() {
            return Err(Error::InvalidInput(
                "--all-apps and --app are mutually exclusive".into(),
            ));
        }
        if !self.all_apps && self.app_ids.is_empty() {
            return Err(Error::InvalidInput(
                "name at least one --app, or pass --all-apps to grant every app".into(),
            ));
        }
        if !self.all_apps {
            if let Some(role) = self.roles.iter().find(|r| r.always_sees_all_apps()) {
                return Err(Error::InvalidInput(format!(
                    "{role:?} always sees every app, so it cannot be limited to specific apps"
                )));
            }
        }
        let visible_apps = ToMany {
            data: self
                .app_ids
                .into_iter()
                .map(|id| ResourceId {
                    resource_type: "apps",
                    id,
                })
                .collect(),
        };
        Ok(CreateBody {
            data: CreateData {
                resource_type: INVITATION_TYPE,
                attributes: InviteAttributes {
                    email: self.email,
                    first_name: self.first_name,
                    last_name: self.last_name,
                    roles: self.roles,
                    all_apps_visible: self.all_apps,
                    provisioning_allowed: self.provisioning_allowed,
                },
                relationships: if self.all_apps {
                    None
                } else {
                    Some(InviteRelationships { visible_apps })
                },
            },
        })
    }
}

/// Team members and pending invitations. Needs a key with the Admin role.
#[async_trait]
pub trait UsersApi {
    /// `GET /v1/users`.
    async fn list_users(&self) -> Result<Vec<User>>;
    /// `GET /v1/userInvitations`.
    async fn list_user_invitations(&self) -> Result<Vec<UserInvitation>>;
    /// `POST /v1/userInvitations`; sends the invitation email.
    async fn invite_user(&self, body: &InviteBody) -> Result<UserInvitation>;
    /// `GET /v1/users/{id}/visibleApps`: the app ids a member can see.
    async fn user_visible_app_ids(&self, user_id: &str) -> Result<Vec<String>>;
    /// `GET /v1/userInvitations/{id}/visibleApps`.
    async fn invitation_visible_app_ids(&self, invitation_id: &str) -> Result<Vec<String>>;
}

#[async_trait]
impl UsersApi for Client {
    async fn list_users(&self) -> Result<Vec<User>> {
        self.list_all::<UserAttributes>("/v1/users", &[("limit", "200")])
            .await
    }

    async fn list_user_invitations(&self) -> Result<Vec<UserInvitation>> {
        self.list_all::<UserInvitationAttributes>("/v1/userInvitations", &[("limit", "200")])
            .await
    }

    async fn invite_user(&self, body: &InviteBody) -> Result<UserInvitation> {
        let doc: Document<UserInvitationAttributes> = self
            .request(Method::POST, "/v1/userInvitations", &[], Some(body))
            .await?;
        Ok(doc.data)
    }

    async fn user_visible_app_ids(&self, user_id: &str) -> Result<Vec<String>> {
        visible_app_ids(self, &format!("/v1/users/{user_id}/visibleApps")).await
    }

    async fn invitation_visible_app_ids(&self, invitation_id: &str) -> Result<Vec<String>> {
        visible_app_ids(
            self,
            &format!("/v1/userInvitations/{invitation_id}/visibleApps"),
        )
        .await
    }
}

async fn visible_app_ids(client: &Client, path: &str) -> Result<Vec<String>> {
    let apps = client
        .list_all::<serde_json::Value>(path, &[("limit", "200"), ("fields[apps]", "name")])
        .await?;
    Ok(apps.into_iter().map(|app| app.id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(roles: Vec<UserRole>, apps: &[&str], all_apps: bool) -> InviteRequest {
        InviteRequest {
            email: "dev@example.com".into(),
            first_name: "Dev".into(),
            last_name: "Eloper".into(),
            roles,
            app_ids: apps.iter().map(|s| s.to_string()).collect(),
            all_apps,
            provisioning_allowed: false,
        }
    }

    #[test]
    fn a_scoped_invite_names_its_apps_and_hides_the_rest() {
        let body = request(vec![UserRole::Developer], &["123"], false)
            .into_body()
            .unwrap();
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(json["data"]["type"], "userInvitations");
        assert_eq!(json["data"]["attributes"]["allAppsVisible"], false);
        assert_eq!(json["data"]["attributes"]["provisioningAllowed"], false);
        assert_eq!(json["data"]["attributes"]["roles"][0], "DEVELOPER");
        assert_eq!(
            json["data"]["relationships"]["visibleApps"]["data"][0],
            serde_json::json!({ "type": "apps", "id": "123" })
        );
    }

    #[test]
    fn no_apps_is_refused_instead_of_defaulting_to_all() {
        assert!(request(vec![UserRole::Developer], &[], false)
            .into_body()
            .is_err());
    }

    #[test]
    fn all_apps_must_be_asked_for_and_cannot_mix_with_a_list() {
        assert!(request(vec![UserRole::Developer], &["1"], true)
            .into_body()
            .is_err());
        let all = request(vec![UserRole::Developer], &[], true)
            .into_body()
            .unwrap();
        assert!(serde_json::to_value(&all).unwrap()["data"]
            .get("relationships")
            .is_none());
    }

    #[test]
    fn admin_cannot_be_scoped_to_an_app() {
        let err = request(vec![UserRole::Admin], &["1"], false)
            .into_body()
            .unwrap_err();
        assert!(err.to_string().contains("Admin"));
    }

    #[test]
    fn an_unknown_role_does_not_break_reading_a_team() {
        let attrs: UserAttributes = serde_json::from_value(serde_json::json!({
            "username": "a@b.c", "roles": ["DEVELOPER", "SOMETHING_NEW"]
        }))
        .unwrap();
        assert_eq!(attrs.roles, vec![UserRole::Developer, UserRole::Other]);
    }
}
