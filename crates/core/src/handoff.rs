//! Context handed to MergeTray by Linear's desktop custom script.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LinearHandoff {
    pub identifier: String,
    pub prompt: String,
    pub work_dir: Option<String>,
    /// The issue's web address, when the Custom script config passes one
    /// (`--issue-url https://linear.app/<workspace>/issue/{{issue.identifier}}`).
    pub url: Option<String>,
}

impl LinearHandoff {
    /// Why this handoff can't open a draft, if it can't.
    ///
    /// # Errors
    ///
    /// A missing identifier or prompt, or an issue URL that isn't a filled-in
    /// `https://` address.
    pub fn validate(&self) -> Result<(), String> {
        if self.identifier.trim().is_empty() || self.prompt.trim().is_empty() {
            return Err("Linear issue identifier and prompt are required".to_owned());
        }
        if let Some(url) = &self.url {
            if url.contains("{{") {
                return Err(format!("Linear did not fill in the issue URL: {url}"));
            }
            if !url.starts_with("https://")
                || url.contains(char::is_whitespace)
                || url::Url::parse(url).is_err()
            {
                return Err(format!("The issue URL must be an https:// address: {url}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::LinearHandoff;

    fn handoff(url: Option<&str>) -> LinearHandoff {
        LinearHandoff {
            identifier: "ENG-7".to_owned(),
            prompt: "Work on ENG-7".to_owned(),
            work_dir: None,
            url: url.map(ToOwned::to_owned),
        }
    }

    #[test]
    fn rejects_other_urls_and_unfilled_templates() {
        assert!(handoff(Some("javascript:alert(1)")).validate().is_err());
        for url in [
            "https://",
            "https://?issue=ENG-7",
            "https://#ENG-7",
            "https://[broken/ENG-7",
        ] {
            assert!(handoff(Some(url)).validate().is_err(), "{url}");
        }
        assert!(
            handoff(Some("https://linear.app/acme/issue/ENG 7"))
                .validate()
                .is_err()
        );
        assert_eq!(
            handoff(Some("https://linear.app/acme/issue/{{issue.url}}")).validate(),
            Err(
                "Linear did not fill in the issue URL: https://linear.app/acme/issue/{{issue.url}}"
                    .to_owned()
            )
        );
    }
}
