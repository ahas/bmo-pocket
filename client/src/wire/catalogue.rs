//! The catalogue's bodies as its callers read and write them (docs/catalogue.md), and what the host and the
//! receiver of the items say to each other (docs/catalogue.md, 「The receiver」).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a personal app's manifest asks for beyond its own folders.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PersonalAppPermissions {
  pub network: Vec<String>,
  pub secrets: Vec<String>,
}

/// CatalogueExtension: the newest version's extension manifest as read (`docs/catalogue.md`, 「The extension
/// manifest」), its texts standing as the entry's title and description.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueExtension {
  #[serde(default)]
  pub publisher: Option<String>,
  #[serde(default)]
  pub version: Option<String>,
  /// The icon's SVG text, where the manifest names one.
  #[serde(default)]
  pub icon_svg: Option<String>,
  /// An icon the showing screen draws by name, where the item carries no icon file of its own.
  #[serde(default)]
  pub icon_name: Option<String>,
  #[serde(default)]
  pub categories: Vec<String>,
  #[serde(default)]
  pub repository: Option<String>,
  #[serde(default)]
  pub engines: BTreeMap<String, String>,
  #[serde(default)]
  pub dependencies: Vec<String>,
  /// The members of a pack: other extensions installed with this one, each `<publisher>.<name>`.
  #[serde(default)]
  pub pack: Vec<String>,
  /// Whether its maker marks it for adults.
  #[serde(default)]
  pub adult: bool,
  /// What it contributes, by contribution point: each a list of its bundle's paths.
  #[serde(default)]
  pub contributes: BTreeMap<String, Vec<String>>,
  /// What each contributed thing is, by contribution point and then by the name it stands under in `contributes`,
  /// as read off the item's own files; a thing it could not tell is left out.
  #[serde(default)]
  pub about: BTreeMap<String, BTreeMap<String, String>>,
}

/// CatalogueVersion: one version of a shared app: when it was shared, its source hash, what it asks for beyond its
/// own folders, and its review report's state and text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueVersion {
  pub version: String,
  pub shared_at: i64,
  pub source_hash: String,
  pub permissions: PersonalAppPermissions,
  /// Its memory pack, empty where it carries none.
  #[serde(default)]
  pub memories: Vec<CatalogueLesson>,
  pub review: CatalogueReview,
  /// The items it holds.
  #[serde(default)]
  pub parts: Vec<CataloguePart>,
  /// What its bundle holds that is neither installed nor run.
  #[serde(default)]
  pub left_out: Vec<CatalogueLeftOut>,
}

/// CataloguePart: one item a plugin's version holds: its kind (`app`, `skill`, `mcp`, `persona`, `system-prompt` or
/// `memory-pack` or `voice`), its folder in the bundle (empty where it is the whole bundle), its texts by locale,
/// what it asks for, the tools it serves, the events a skill runs commands on and, for a voice, what is shown of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePart {
  pub kind: String,
  pub name: String,
  #[serde(default)]
  pub path: String,
  #[serde(default)]
  pub titles: BTreeMap<String, String>,
  #[serde(default)]
  pub descriptions: BTreeMap<String, String>,
  pub permissions: PersonalAppPermissions,
  #[serde(default)]
  pub tools: Vec<CataloguePartTool>,
  #[serde(default)]
  pub hooks: Vec<String>,
  /// How an MCP server is reached, told for the newest version's alone.
  #[serde(default)]
  pub server: Option<CatalogueServer>,
  /// What is shown of a voice.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub voice: Option<CataloguePartVoice>,
  /// The name a persona of a kept version is chosen by once installed; a preview names none.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub piece: Option<String>,
}

/// CataloguePartVoice: what a voice is shown by before it is installed: the language it speaks, where it comes from,
/// the terms it is used under, the files fetched for it and the repository they are fetched from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePartVoice {
  pub speaks: String,
  pub source: String,
  pub license: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub license_url: Option<String>,
  #[serde(default)]
  pub files: Vec<CataloguePartVoiceFile>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub repository: Option<String>,
}

/// CataloguePartVoiceFile: one file a voice is fetched as.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePartVoiceFile {
  pub name: String,
  pub bytes: u64,
}

/// CataloguePartTool: one tool an item serves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePartTool {
  pub name: String,
  #[serde(default)]
  pub title: Option<String>,
  #[serde(default)]
  pub description: String,
}

/// CatalogueLeftOut: something a bundle holds that there is no place for, so it is neither installed nor run:
/// a `hook`, a `command`, an `agent`, an `mcp` or an `lsp` server declaration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueLeftOut {
  pub kind: String,
  pub name: String,
  #[serde(default)]
  pub path: String,
}

/// CatalogueListing: how a plugin presents itself beside its name and one-line description.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueListing {
  /// What it is used for, none where its publisher names no category.
  #[serde(default)]
  pub category: Option<String>,
  /// The long description by locale.
  #[serde(default)]
  pub details: BTreeMap<String, String>,
  #[serde(default)]
  pub icon: Option<CatalogueIcon>,
  /// The introduction pictures, in order.
  #[serde(default)]
  pub pictures: Vec<CataloguePicture>,
  #[serde(default)]
  pub links: CatalogueLinks,
  #[serde(default)]
  pub developer: Option<String>,
}

/// CataloguePicture: a picture a listing names, its bytes read by its hash; `type` is `image/png`, `image/jpeg` or
/// `image/svg+xml`, and an SVG may give no size.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CataloguePicture {
  pub sha256: String,
  #[serde(rename = "type")]
  pub kind: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub width: Option<u32>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub height: Option<u32>,
}

/// CataloguePictureEdit: a picture as a listing edit gives it, one of the two: new bytes in base64, or the hash of
/// one the listing holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CataloguePictureEdit {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub data: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub sha256: Option<String>,
}

/// CatalogueIconEdit: an icon as a listing edit gives it, one of the three.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogueIconEdit {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub svg: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub picture: Option<CataloguePictureEdit>,
}

/// CatalogueIcon: an SVG's text, the name of an icon the screen draws, or a PNG or JPEG; one of the three.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CatalogueIcon {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub svg: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub picture: Option<CataloguePicture>,
}

/// CatalogueLinks: the `https` addresses a listing names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CatalogueLinks {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub documentation: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub support: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub website: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub privacy: Option<String>,
}

// A key that stands in the body, `null` included, as against one left out.
fn given<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
  from: D,
) -> Result<Option<Option<T>>, D::Error> {
  Option::deserialize(from).map(Some)
}

/// CatalogueListingEdit: what a publisher sets of a plugin's listing, texts in one language: a key left out stays as
/// it is, `null` takes away what may be empty, and `links` replaces the links whole. What it names is the
/// publisher's from then on, so only what they set or changed is sent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueListingEdit {
  /// The locale the texts are written in, the record's own where left out.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub language: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub title: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub description: Option<String>,
  #[serde(default, deserialize_with = "given", skip_serializing_if = "Option::is_none")]
  pub details: Option<Option<String>>,
  #[serde(default, deserialize_with = "given", skip_serializing_if = "Option::is_none")]
  pub category: Option<Option<String>>,
  #[serde(default, deserialize_with = "given", skip_serializing_if = "Option::is_none")]
  pub icon: Option<Option<CatalogueIconEdit>>,
  /// The introduction pictures whole, in order: an empty list takes all away.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub pictures: Option<Vec<CataloguePictureEdit>>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub links: Option<CatalogueLinks>,
  #[serde(default, deserialize_with = "given", skip_serializing_if = "Option::is_none")]
  pub developer: Option<Option<String>>,
}

/// CatalogueOrigin: what the store installed of a company from a GitHub repository: the ref and commit the
/// installed version was pinned to, and the newest commit the store has seen upstream, with whether that makes an
/// update wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueOrigin {
  pub repository: String,
  pub git_ref: String,
  pub commit: String,
  #[serde(default)]
  pub upstream: Option<String>,
  #[serde(default)]
  pub waiting: bool,
}

/// CatalogueLesson: one lesson of a version's memory pack as its maker wrote it, which stands in the brain of every
/// agent a holder of a copy owns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueLesson {
  pub key: String,
  /// `tip` or `check`.
  #[serde(rename = "type")]
  pub kind: String,
  /// The instruction.
  pub text: String,
  /// The situations that call for it, each in a brain node's words.
  #[serde(default)]
  pub situations: Vec<String>,
  /// The matters that call for it, each in a node's words.
  #[serde(default)]
  pub matters: Vec<String>,
  /// Whether it stands before every turn.
  #[serde(default)]
  pub always: bool,
  /// 1 to 10, where the maker gave one.
  #[serde(default)]
  pub importance: Option<i64>,
}

/// CatalogueReview: a version's review report: `pending`, `written` with its text, or `failed` with why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueReview {
  pub state: String,
  #[serde(default)]
  pub report: Option<String>,
  #[serde(default)]
  pub at: Option<i64>,
}

/// CatalogueApproval: whether a head must approve the newest version before anybody installs it, and whether one did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueApproval {
  pub required: bool,
  pub approved: bool,
}

/// CatalogueCopy: the reader's copy of a shared app: the version it stands on, and how it came (`self` or `unit`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueCopy {
  pub version: String,
  pub how: String,
}

/// CatalogueMay: what the reader may do with a shared app; `recall` and `turnOn` name the links they may do it at,
/// `unit:<id>` for a unit they head and `platform` for the administrator.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueMay {
  pub install: bool,
  pub update: bool,
  pub uninstall: bool,
  pub clone: bool,
  pub withdraw: bool,
  pub approve: bool,
  pub promote: bool,
  /// Whether the reader sets the listing and a locale's text: its owner, by relation.
  #[serde(default)]
  pub text: bool,
  /// Whether the reader asks for the other languages to be filled: the maker, the owner and a head of the maker's
  /// home unit.
  #[serde(default)]
  pub translate: bool,
  pub recall: Vec<String>,
  pub turn_on: Vec<String>,
  /// Whether the reader switches an item off and on for themselves at their own link: a built-in's own switch.
  #[serde(default)]
  pub turn_on_own: bool,
}

/// CatalogueServer: how a shared MCP server is reached, read off its newest version's `mcp.toml`: `local`, its
/// `command`; or `remote`, its `url`, its `auth` (`none`, `bearer` or `header`), the `header` it is sent in and the
/// name of the `secret` each receiver holds, never its value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueServer {
  pub transport: String,
  #[serde(default)]
  pub url: Option<String>,
  #[serde(default)]
  pub auth: Option<String>,
  #[serde(default)]
  pub header: Option<String>,
  #[serde(default)]
  pub secret: Option<String>,
  #[serde(default)]
  pub command: Option<Vec<String>>,
}

/// CatalogueApp: a shared app as its reader sees it in their company's catalogue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueApp {
  pub id: String,
  /// The kind of the one item it holds, `plugin` where it holds several.
  pub kind: String,
  pub key: String,
  pub name: String,
  /// The maker's language's title and description.
  pub title: String,
  pub description: String,
  /// The maker's language, where the item names one.
  #[serde(default)]
  pub language: Option<String>,
  /// The text by locale, each locale it is written in.
  #[serde(default)]
  pub titles: BTreeMap<String, String>,
  #[serde(default)]
  pub descriptions: BTreeMap<String, String>,
  /// The locales whose text a translation wrote.
  #[serde(default)]
  pub machine: Vec<String>,
  /// How an MCP server is reached; none for any other kind.
  #[serde(default)]
  pub server: Option<CatalogueServer>,
  /// The items the newest version holds.
  #[serde(default)]
  pub parts: Vec<CataloguePart>,
  /// What the newest version's bundle holds that is neither installed nor run.
  #[serde(default)]
  pub left_out: Vec<CatalogueLeftOut>,
  #[serde(default)]
  pub listing: CatalogueListing,
  /// When it was first shared, or when a built-in was registered; 0 where that is not recorded.
  #[serde(default)]
  pub shared_at: i64,
  /// The newest version's extension manifest, null where it carries none.
  #[serde(default)]
  pub extension: Option<CatalogueExtension>,
  /// Whether the entry is one of the platform's own built-in extensions, which no one installs or uninstalls.
  #[serde(default)]
  pub built_in: bool,
  /// For a built-in, whether its app stands on for the reader; null where the entry is no built-in's, since a
  /// shared item's standing is told by its `installed` copy.
  #[serde(default)]
  pub on: Option<bool>,
  pub maker: String,
  pub owner: String,
  pub targets: Vec<Value>,
  pub version: String,
  pub versions: Vec<CatalogueVersion>,
  pub permissions: PersonalAppPermissions,
  /// The newest version's memory pack, empty where it carries none.
  #[serde(default)]
  pub memories: Vec<CatalogueLesson>,
  pub review: CatalogueReview,
  pub approval: CatalogueApproval,
  pub installs: i64,
  #[serde(default)]
  pub withdrawn: Option<i64>,
  #[serde(default)]
  pub promotion: Option<Value>,
  #[serde(default)]
  pub installed: Option<CatalogueCopy>,
  /// Where the store installed the item from outside the catalogue, null for one a person shared.
  #[serde(default)]
  pub origin: Option<CatalogueOrigin>,
  /// Where the store installed the item from an outside skill registry, null for any other.
  #[serde(default)]
  pub registry_origin: Option<CatalogueRegistryOrigin>,
  pub update_waiting: bool,
  pub permissions_grown: bool,
  pub may: CatalogueMay,
}

/// CatalogueNotice: what the reader is told of: an app shared with them since they last looked (`shared`), a copy
/// waiting for them to confirm what it asks for (`update`), or a version waiting for their approval (`approval`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueNotice {
  pub kind: String,
  pub app: String,
  pub at: i64,
}

/// CatalogueList: the reader's company's catalogue as they see it: the targets they may share with, the apps, their
/// notices, and when they last looked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueList {
  pub company: String,
  pub ceiling: Vec<String>,
  pub apps: Vec<CatalogueApp>,
  pub notices: Vec<CatalogueNotice>,
  #[serde(default)]
  pub seen_at: Option<i64>,
}

/// CatalogueSource: a version's source, checked against the hash recorded as it was shared, every file by its path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueSource {
  pub version: String,
  pub source_hash: String,
  pub files: BTreeMap<String, String>,
}

/// CataloguePartRef: one of the reader's own items a share names, `app` and `mcp` of their PC's 'my apps',
/// `skill` of their skills at home and `voice` of their own voices; a `persona` carries its words here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePartRef {
  pub kind: String,
  pub name: String,
  /// A persona's words, as they are shared.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub text: Option<String>,
  /// A persona's or a voice's title, in the share's language.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub title: Option<String>,
  /// A persona's or a voice's one-line description; its title where left out.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub description: Option<String>,
}

/// CatalogueShare: a plugin of the reader's own items shared under its name, with whom: each target `{"team": true}`,
/// `{"heads": true}`, `{"company": true}`, `{"person": <user>}`, `{"group": <id>}` or `{"unit": <id>}`; none shares
/// with the team and the heads. Naming no `parts`, it holds the one item of that name and `kind`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueShare {
  pub name: String,
  #[serde(default)]
  pub parts: Vec<CataloguePartRef>,
  #[serde(default)]
  pub listing: Option<CatalogueListingEdit>,
  #[serde(default)]
  pub targets: Vec<Value>,
  /// `app` where left out, for an app or an MCP server of the PC's 'my apps'; `skill` for an own skill at home.
  #[serde(default)]
  pub kind: Option<String>,
  /// The language its plain text is written in, one of `ko`, `en`, `ja` and `zh-CN`; `en` where left out.
  #[serde(default)]
  pub language: Option<String>,
}

/// CatalogueGithub: an item the store is asked to install from a GitHub repository: its address, with the ref to
/// pin where the address names none, and the language its plain text is written in where the item names none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueGithub {
  /// `https://github.com/<owner>/<name>`, its `/tree/<ref>` part, or the short `<owner>/<name>@<ref>`.
  pub url: String,
  /// The commit an install was shown, refused where the ref stands elsewhere now.
  #[serde(default)]
  pub commit: Option<String>,
  #[serde(default)]
  pub language: Option<String>,
  /// The road an install is reviewed on where no registered supervisor can review it; the administrator's and the
  /// service's alone to name. A preview reads it not.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub review_road: Option<CatalogueReviewRoad>,
}

/// CatalogueReviewRoad: the provider and model a review is asked of, and the effort it takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueReviewRoad {
  pub provider: String,
  pub model: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub effort: Option<String>,
}

/// CatalogueIndexList: a public plugin list an installation reads: a GitHub repository's address or an `https`
/// `.json` address, and whether it is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogueIndexList {
  pub address: String,
  pub on: bool,
}

/// CatalogueIndexes: the public plugin lists read, and the owners and `<owner>/<name>` repositories this
/// installation leaves out of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogueIndexes {
  pub lists: Vec<CatalogueIndexList>,
  pub blocked: Vec<String>,
}

/// CataloguePublicIcon: a public plugin's icon file in its repository, at the listed commit, with its hash and type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CataloguePublicIcon {
  pub path: String,
  pub sha256: String,
  #[serde(rename = "type")]
  pub kind: String,
}

/// CataloguePublicPlugin: one repository a public list names, as the list states it, with the address of the list it
/// came from. Its texts are the repository's own and are drawn as text alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePublicPlugin {
  pub repository: String,
  pub commit: String,
  pub name: String,
  /// The one item's kind, or `plugin` for several.
  pub kind: String,
  pub titles: BTreeMap<String, String>,
  pub descriptions: BTreeMap<String, String>,
  /// The locale a plain text was written in.
  pub language: String,
  #[serde(default)]
  pub category: Option<String>,
  #[serde(default)]
  pub developer: Option<String>,
  #[serde(default)]
  pub icon_name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub icon: Option<CataloguePublicIcon>,
  /// The count of its items by kind.
  pub kinds: BTreeMap<String, u64>,
  pub stars: u64,
  /// The commit's moment, RFC 3339.
  pub updated_at: String,
  pub adult: bool,
  #[serde(default)]
  pub source: String,
}

/// CataloguePublicSource: one list read: its address, what its file says of itself where one was ever read, when it
/// was last read in epoch milliseconds, and why the latest look failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePublicSource {
  pub address: String,
  #[serde(default)]
  pub title: Option<String>,
  #[serde(default)]
  pub site: Option<String>,
  /// The report form's address, which takes the reported repository as the query `repository`.
  #[serde(default)]
  pub report: Option<String>,
  #[serde(default)]
  pub topic: Option<String>,
  #[serde(default)]
  pub read_at: Option<i64>,
  #[serde(default)]
  pub failure: Option<String>,
}

/// CataloguePublicPage: a page of the public plugins found, with how many there are and the next page's cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePublicPage {
  pub items: Vec<CataloguePublicPlugin>,
  pub total: u64,
  #[serde(default)]
  pub next_cursor: Option<String>,
  pub sources: Vec<CataloguePublicSource>,
}

/// CatalogueRegistry: an outside skill registry the store is attached to: its id, its name and its site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueRegistry {
  pub id: String,
  pub title: String,
  pub site: String,
}

/// CatalogueRegistries: the registries attached to the store for a reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CatalogueRegistries {
  pub items: Vec<CatalogueRegistry>,
}

/// CatalogueRegistryHit: one skill a registry lists, under its publisher, with its canonical page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueRegistryHit {
  pub publisher: String,
  pub slug: String,
  pub title: String,
  pub summary: String,
  /// The newest version, where the registry's listing says it.
  #[serde(default)]
  pub version: Option<String>,
  pub page: String,
}

/// CatalogueRegistryHits: a page of a registry's skills, with the cursor of the next where one stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueRegistryHits {
  pub items: Vec<CatalogueRegistryHit>,
  #[serde(default)]
  pub next_cursor: Option<String>,
}

/// CatalogueRegistryPick: a skill of a registry the store is asked to show or install. An install names the
/// publisher, version and source hash its reader was shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueRegistryPick {
  pub publisher: String,
  pub slug: String,
  #[serde(default)]
  pub version: Option<String>,
  #[serde(default)]
  pub source_hash: Option<String>,
  #[serde(default)]
  pub language: Option<String>,
}

/// CatalogueRegistryVerdict: what the registry's own scan says of a version: `clean`, `suspicious`, `malicious`
/// or `unscanned`, with its words and the page they stand on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueRegistryVerdict {
  pub state: String,
  pub summary: String,
  pub page: String,
}

/// CatalogueRegistryPreview: what the store shows of a registry's skill before it installs anything: the item as
/// its own manifest gives it, the version and source hash it would be pinned to, and the registry's verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueRegistryPreview {
  pub registry: String,
  pub publisher: String,
  pub slug: String,
  pub version: String,
  pub source_hash: String,
  pub page: String,
  pub verdict: CatalogueRegistryVerdict,
  pub file_count: i64,
  #[serde(default)]
  pub readme: Option<String>,
  pub kind: String,
  pub name: String,
  /// The texts as the item writes them: one string, or the text of each locale it is written in.
  pub title: Value,
  pub description: Value,
  pub language: Value,
  pub permissions: PersonalAppPermissions,
  pub memories: Vec<CatalogueLesson>,
  #[serde(default)]
  pub extension: Option<CatalogueExtension>,
}

/// CatalogueRegistryOrigin: what the store installed of a company from an outside registry: the pinned version and
/// source hash, the verdict, and the newest version seen upstream, with whether that makes an update wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueRegistryOrigin {
  pub registry: String,
  pub publisher: String,
  pub slug: String,
  pub version: String,
  pub source_hash: String,
  pub verdict: String,
  #[serde(default)]
  pub upstream: Option<String>,
  #[serde(default)]
  pub waiting: bool,
}

/// CataloguePreview: what the store shows of a repository before it installs anything — the item as its own manifest
/// gives it, what it contributes and asks for, the publisher and icon, the commit it would be pinned to, and its
/// README where the repository carries one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePreview {
  pub repository: String,
  #[serde(default)]
  pub git_ref: Option<String>,
  pub commit: String,
  pub file_count: i64,
  #[serde(default)]
  pub readme: Option<String>,
  pub kind: String,
  pub name: String,
  /// The texts as the item writes them: one string, or the text of each locale it is written in.
  pub title: Value,
  pub description: Value,
  pub language: Value,
  pub permissions: PersonalAppPermissions,
  pub memories: Vec<CatalogueLesson>,
  #[serde(default)]
  pub extension: Option<CatalogueExtension>,
  #[serde(default)]
  pub parts: Vec<CataloguePart>,
  #[serde(default)]
  pub left_out: Vec<CatalogueLeftOut>,
  #[serde(default)]
  pub listing: CatalogueListing,
}

/// CatalogueBuiltin: a built-in extension switched off or on: for the reader themselves where `unit` is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueBuiltin {
  pub on: bool,
  #[serde(default)]
  pub unit: Option<i64>,
}

/// CatalogueText: one locale's title and description set on a shared item, or the locale cleared where both are
/// null.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueText {
  pub locale: String,
  #[serde(default)]
  pub title: Option<String>,
  #[serde(default)]
  pub description: Option<String>,
}

/// CatalogueUnitSwitch: a shared app turned on or off for a unit, locked for those under it where `lock` says so.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueUnitSwitch {
  pub on: bool,
  #[serde(default)]
  pub lock: bool,
}

/// CatalogueRecall: the unit a head recalls a shared app at; none for the administrator's recall at the platform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueRecall {
  #[serde(default)]
  pub unit: Option<i64>,
}

/// CatalogueApprove: the version a head approves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueApprove {
  pub version: String,
}

/// CataloguePromote: the request to make a shared app a platform app, with a note for the administrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePromote {
  #[serde(default)]
  pub note: String,
}

/// CataloguePromotion: one request to make a shared app a platform app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePromotion {
  pub company: String,
  pub id: String,
  pub title: String,
  pub maker: String,
  pub by: String,
  pub at: i64,
  pub note: String,
}

/// CataloguePromotions: every company's requests to make a shared app a platform app, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CataloguePromotions {
  pub items: Vec<CataloguePromotion>,
}

/// CatalogueSeen: when the reader last looked at what was shared with them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueSeen {
  pub at: i64,
}

/// The receiver the host places items into: the address it is called at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemReceiver {
  pub address: String,
}

/// CheckRequest: `POST /installed-items/{account}/{appId}/check`: whether these items could be placed for the
/// account, nothing written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CheckRequest {
  pub key: String,
  pub parts: Vec<CataloguePart>,
}

/// PlaceRequest: `POST /installed-items/{account}/{appId}/place`: the account's copy moved onto a version. `parts`
/// are that version's items, `every` the items of every version, which tells what of an older copy to drop, `lessons`
/// the version's memory pack, and `first` whether the account holds no copy, so what a failure placed is taken back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaceRequest {
  pub key: String,
  pub version: String,
  /// The bundle's source hash.
  pub hash: String,
  pub files: BTreeMap<String, String>,
  pub parts: Vec<CataloguePart>,
  pub every: Vec<CataloguePart>,
  pub lessons: Vec<Value>,
  pub first: bool,
}

/// HeldRequest: `POST /installed-items/{account}/{appId}/remove` takes the account's copy away, and `.../adopt`
/// makes its items the account's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HeldRequest {
  pub key: String,
  pub every: Vec<CataloguePart>,
}

/// SettleRequest: `POST /installed-items/{account}/{appId}/settle`: the lessons and voices held for the account set
/// to the installed copy, no lessons where the account holds none or its version carries none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettleRequest {
  pub key: String,
  pub lessons: Vec<Value>,
}

/// OwnItemQuery: `GET /own-items/{account}/{kind}/{name}`: the title and description a voice is shared under,
/// where the share names them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OwnItemQuery {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub title: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub description: Option<String>,
}

/// OwnItem: an item of the account's own as a share files it, each file of its folder by its path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OwnItem {
  pub files: BTreeMap<String, String>,
}

/// ReviewRunRequest: `POST /review-runs`: one input reviewed for the maker, on the road named where one is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRunRequest {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub account: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub road: Option<CatalogueReviewRoad>,
  pub input: String,
}

/// ReviewRun: the report of a review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewRun {
  pub report: String,
}

/// TranslationRunRequest: `POST /translation-runs`: one text rendered in a language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TranslationRunRequest {
  pub purpose: String,
  pub language: String,
  pub text: String,
}

/// TranslationRun: the text as it came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TranslationRun {
  pub text: String,
}

/// Where a plugin installed from a GitHub repository came from, as the host keeps it: the ref followed and the
/// commit pinned, who installed it, the newest commit seen upstream, and whether the repository was ever found in a
/// public list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryRow {
  pub repository: String,
  pub git_ref: String,
  pub commit: String,
  pub account: String,
  #[serde(default)]
  pub checked_at: i64,
  #[serde(default)]
  pub upstream: String,
  #[serde(default)]
  pub waiting: bool,
  #[serde(default)]
  pub listed: bool,
}

/// Where a plugin installed from an outside registry came from, as the host keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RegistryRow {
  pub registry: String,
  pub publisher: String,
  pub slug: String,
  pub version: String,
  pub source_hash: String,
  pub verdict: String,
  pub account: String,
  #[serde(default)]
  pub checked_at: i64,
  #[serde(default)]
  pub upstream: String,
  #[serde(default)]
  pub waiting: bool,
}

/// One origin handed over, of an item of a company.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Handed<T> {
  pub company: i64,
  pub item: String,
  #[serde(flatten)]
  pub row: T,
}

/// CatalogueHandover: `PUT /catalogue-handover`: the origins and the list setting kept elsewhere so far, handed to
/// the host; `indexes` is left out where no setting is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CatalogueHandover {
  #[serde(default)]
  pub github: Vec<Handed<RepositoryRow>>,
  #[serde(default)]
  pub registry: Vec<Handed<RegistryRow>>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub indexes: Option<CatalogueIndexes>,
}

/// What became of one kind of thing handed over: `given` of them, `held` as given, `kept` where the host's own
/// stood against it, and `missing` where no such item stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandoverCounts {
  pub given: u64,
  pub held: u64,
  pub kept: u64,
  pub missing: u64,
}

/// CatalogueHandoverAnswer: the counts of each kind handed over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CatalogueHandoverAnswer {
  pub github: HandoverCounts,
  pub registry: HandoverCounts,
  pub indexes: HandoverCounts,
}

/// CatalogueInstalled: a persona or voice installed for an account: the name it is chosen by (`item`), its titles
/// by locale, the plugin holding it and that plugin's icon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueInstalled {
  pub kind: String,
  pub item: String,
  pub titles: BTreeMap<String, String>,
  pub app: String,
  pub icon: Option<CatalogueIcon>,
}

/// CatalogueInstalledList: what stands installed for an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueInstalledList {
  pub items: Vec<CatalogueInstalled>,
}
