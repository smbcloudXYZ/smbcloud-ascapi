//! `AgeRatingDeclaration` — the age rating questionnaire of an `AppInfo`.
//!
//! These are declarations the developer makes to Apple, so nothing here fills
//! one in. An update holds exactly the answers it was given, and a field or
//! value Apple's spec (4.6.1) does not list is refused before sending.

use async_trait::async_trait;
use reqwest::Method;
use serde_json::{Map, Value};
use smbcloud_ascapi_core::jsonapi::{Document, UpdateBody, UpdateData};
use smbcloud_ascapi_core::Client;
use smbcloud_ascapi_core::Result;

pub const RESOURCE_TYPE: &str = "ageRatingDeclarations";

/// Answers by their API field name.
pub type AgeRatingAnswers = Map<String, Value>;

#[derive(Debug, Clone, Copy)]
enum Kind {
    Frequency,
    YesNo,
    OneOf(&'static [&'static str]),
    Text,
}

const FREQUENCY: &[&str] = &[
    "NONE",
    "INFREQUENT_OR_MILD",
    "FREQUENT_OR_INTENSE",
    "INFREQUENT",
    "FREQUENT",
];

/// The questions about content and features.
const QUESTIONS: &[(&str, Kind)] = &[
    ("advertising", Kind::YesNo),
    ("ageAssurance", Kind::YesNo),
    ("alcoholTobaccoOrDrugUseOrReferences", Kind::Frequency),
    ("contests", Kind::Frequency),
    ("datingAndRelationships", Kind::YesNo),
    ("gambling", Kind::YesNo),
    ("gamblingSimulated", Kind::Frequency),
    ("gunsOrOtherWeapons", Kind::Frequency),
    ("healthOrWellnessTopics", Kind::YesNo),
    ("horrorOrFearThemes", Kind::Frequency),
    ("lootBox", Kind::YesNo),
    ("matureOrSuggestiveThemes", Kind::Frequency),
    ("medicalOrTreatmentInformation", Kind::Frequency),
    ("messagingAndChat", Kind::YesNo),
    ("parentalControls", Kind::YesNo),
    ("profanityOrCrudeHumor", Kind::Frequency),
    ("sexualContentGraphicAndNudity", Kind::Frequency),
    ("sexualContentOrNudity", Kind::Frequency),
    ("sharedLocation", Kind::YesNo),
    ("socialMedia", Kind::YesNo),
    ("socialMediaAgeRestricted", Kind::YesNo),
    ("unrestrictedWebAccess", Kind::YesNo),
    ("userGeneratedContent", Kind::YesNo),
    ("violenceCartoonOrFantasy", Kind::Frequency),
    ("violenceRealistic", Kind::Frequency),
    (
        "violenceRealisticProlongedGraphicOrSadistic",
        Kind::Frequency,
    ),
];

/// Overrides and extra details, which are optional.
const SETTINGS: &[(&str, Kind)] = &[
    (
        "ageRatingOverride",
        Kind::OneOf(&[
            "NONE",
            "NINE_PLUS",
            "THIRTEEN_PLUS",
            "SIXTEEN_PLUS",
            "SEVENTEEN_PLUS",
            "UNRATED",
        ]),
    ),
    (
        "ageRatingOverrideV2",
        Kind::OneOf(&[
            "NONE",
            "NINE_PLUS",
            "THIRTEEN_PLUS",
            "SIXTEEN_PLUS",
            "EIGHTEEN_PLUS",
            "UNRATED",
        ]),
    ),
    (
        "koreaAgeRatingOverride",
        Kind::OneOf(&[
            "NONE",
            "ALL",
            "TWELVE_PLUS",
            "FIFTEEN_PLUS",
            "NINETEEN_PLUS",
        ]),
    ),
    ("gracRatingClassificationNumber", Kind::Text),
    ("developerAgeRatingInfoUrl", Kind::Text),
];

/// Check answers read from a file and keep the ones to send. A `null` means
/// "not answered", so the output of a read can be edited and sent back.
pub fn parse_answers(value: Value) -> std::result::Result<AgeRatingAnswers, String> {
    let Value::Object(fields) = value else {
        return Err("expected a JSON object of answers".to_string());
    };
    let mut answers = Map::new();
    for (name, answer) in fields {
        if answer.is_null() {
            continue;
        }
        if name == "kidsAgeBand" {
            return Err(
                "kidsAgeBand puts the app in the Kids category for good; set it in App Store \
                 Connect"
                    .to_string(),
            );
        }
        let Some((_, kind)) = QUESTIONS
            .iter()
            .chain(SETTINGS)
            .find(|(known, _)| *known == name)
        else {
            return Err(format!("unknown age rating field {name:?}"));
        };
        let valid = match kind {
            Kind::Frequency => answer.as_str().is_some_and(|a| FREQUENCY.contains(&a)),
            Kind::YesNo => answer.is_boolean(),
            Kind::OneOf(values) => answer.as_str().is_some_and(|a| values.contains(&a)),
            Kind::Text => answer.is_string(),
        };
        if !valid {
            let expected = match kind {
                Kind::Frequency => format!("one of {}", FREQUENCY.join(", ")),
                Kind::YesNo => "true or false".to_string(),
                Kind::OneOf(values) => format!("one of {}", values.join(", ")),
                Kind::Text => "a string".to_string(),
            };
            return Err(format!(
                "{name}: {answer} is not valid, expected {expected}"
            ));
        }
        answers.insert(name, answer);
    }
    // A read returns the deprecated override next to its replacement, and
    // Apple refuses a write that carries both.
    if answers.contains_key("ageRatingOverrideV2") {
        if let Some(old) = answers.remove("ageRatingOverride") {
            if old != "NONE" && Some(&old) != answers.get("ageRatingOverrideV2") {
                return Err(
                    "ageRatingOverride is deprecated and disagrees with ageRatingOverrideV2; \
                     remove it"
                        .to_string(),
                );
            }
        }
    }
    if answers.is_empty() {
        return Err("no answers to send".to_string());
    }
    Ok(answers)
}

/// The questions `stored` holds no answer for. Apple asks some of them only
/// depending on other answers.
pub fn unanswered(stored: &AgeRatingAnswers) -> Vec<&'static str> {
    QUESTIONS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| stored.get(*name).is_none_or(Value::is_null))
        .collect()
}

/// Names of the fields in `sent` that `stored` does not hold exactly.
pub fn mismatched<'a>(sent: &'a AgeRatingAnswers, stored: &AgeRatingAnswers) -> Vec<&'a str> {
    sent.iter()
        .filter(|(name, answer)| stored.get(*name) != Some(*answer))
        .map(|(name, _)| name.as_str())
        .collect()
}

#[derive(Debug, Clone)]
pub struct AgeRatingDeclaration {
    pub id: String,
    pub answers: AgeRatingAnswers,
}

#[async_trait]
pub trait AgeRatingApi {
    /// `GET /v1/appInfos/{id}/ageRatingDeclaration`
    async fn get_age_rating(&self, app_info_id: &str) -> Result<AgeRatingDeclaration>;

    /// `PATCH /v1/ageRatingDeclarations/{id}` with the given answers only.
    async fn update_age_rating(&self, id: &str, answers: &AgeRatingAnswers) -> Result<()>;
}

#[async_trait]
impl AgeRatingApi for Client {
    async fn get_age_rating(&self, app_info_id: &str) -> Result<AgeRatingDeclaration> {
        let path = format!("/v1/appInfos/{app_info_id}/ageRatingDeclaration");
        let doc: Document<AgeRatingAnswers> =
            self.request(Method::GET, &path, &[], None::<&()>).await?;
        Ok(AgeRatingDeclaration {
            id: doc.data.id,
            answers: doc.data.attributes,
        })
    }

    async fn update_age_rating(&self, id: &str, answers: &AgeRatingAnswers) -> Result<()> {
        let path = format!("/v1/ageRatingDeclarations/{id}");
        let body = UpdateBody {
            data: UpdateData {
                resource_type: RESOURCE_TYPE,
                id: id.to_string(),
                attributes: answers,
            },
        };
        let _: Document<AgeRatingAnswers> =
            self.request(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_saved_read_can_be_sent_back_and_nothing_is_filled_in() {
        let answers = parse_answers(json!({
            "gambling": false,
            "contests": "NONE",
            "sharedLocation": null,
            "kidsAgeBand": null
        }))
        .unwrap();
        assert_eq!(
            Value::Object(answers),
            json!({ "contests": "NONE", "gambling": false })
        );
    }

    /// Apple answers 409 `AGE_RATING_OVERRIDE_V1_AND_V2_NOT_ALLOWED`, seen
    /// 2026-12-25 sending a read straight back.
    #[test]
    fn the_deprecated_override_is_not_sent_with_its_replacement() {
        let answers = parse_answers(json!({
            "ageRatingOverride": "NONE",
            "ageRatingOverrideV2": "SIXTEEN_PLUS"
        }))
        .unwrap();
        assert_eq!(
            Value::Object(answers),
            json!({ "ageRatingOverrideV2": "SIXTEEN_PLUS" })
        );
        assert!(parse_answers(json!({
            "ageRatingOverride": "SEVENTEEN_PLUS",
            "ageRatingOverrideV2": "NONE"
        }))
        .is_err());
    }

    #[test]
    fn a_mistyped_field_or_value_is_refused() {
        for (answers, expected) in [
            (json!({ "gamblin": false }), "unknown age rating field"),
            (json!({ "gambling": "NONE" }), "true or false"),
            (json!({ "contests": "SOMETIMES" }), "INFREQUENT_OR_MILD"),
            (json!({ "kidsAgeBand": "FIVE_AND_UNDER" }), "Kids category"),
            (json!({}), "no answers"),
            (json!([]), "JSON object"),
        ] {
            let error = parse_answers(answers).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn missing_and_null_questions_are_unanswered() {
        let stored = json!({ "gambling": false, "contests": null });
        let missing = unanswered(stored.as_object().unwrap());
        assert!(missing.contains(&"contests") && missing.contains(&"lootBox"));
        assert!(!missing.contains(&"gambling"));
    }

    #[test]
    fn a_read_back_names_the_answer_that_differs() {
        let sent = parse_answers(json!({ "gambling": false, "lootBox": false })).unwrap();
        let stored = json!({ "gambling": false, "lootBox": true });
        assert_eq!(mismatched(&sent, stored.as_object().unwrap()), ["lootBox"]);
    }
}
