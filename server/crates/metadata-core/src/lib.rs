use serde::{Deserialize, Serialize};
pub mod media;
pub mod nfo;
pub const CAST_FIELDS: [&str; 5] = ["cast", "voice_actors", "actresses", "actors", "other_cast"];
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Actor,
    Voice,
    Director,
    Writer,
    Crew,
}
impl Role {
    pub fn code(self) -> &'static str {
        match self {
            Self::Actor => "actor",
            Self::Voice => "voice",
            Self::Director => "director",
            Self::Writer => "writer",
            Self::Crew => "crew",
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputOptions {
    pub metadata: bool,
    pub raw: bool,
    pub nfo: bool,
    pub poster: bool,
    pub backdrop: bool,
    pub stills: bool,
    pub portraits: Vec<Role>,
    pub synopsis: bool,
    pub ratings: bool,
    pub credits: bool,
    pub episodes: bool,
    pub prefix: String,
    pub directory: String,
}
impl OutputOptions {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.directory.len() > 256 || self.prefix.len() > 256 || self.portraits.len() > 5 {
            return Err("请检查命名模板长度和头像类别");
        }
        Ok(())
    }
}
#[derive(Serialize)]
pub struct OutputFile {
    pub path: String,
    pub kind: &'static str,
    pub person: Option<String>,
    pub url: String,
}

#[cfg(test)]
mod tests;
