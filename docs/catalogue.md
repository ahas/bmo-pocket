# The company catalogue

## What it is

- **The catalogue is where what a person shares with their company stands,** one catalogue a company, kept at home
  beside the registry, so a receiver installs it whether or not the maker's PC is on. What is shared is a plugin,
  holding one item or several, each of one of seven kinds (「Kinds」): a personal app, a skill, an MCP server, a persona,
  a system prompt, a voice or a memory pack.
  What is kept is the item's source, never a
  build: each receiver builds it from that source where it is built at all, and a reader or a head reads it before
  anything runs. The catalogue calls every item an app in its files and verbs, whatever its kind.
- **It lives under the data root, in the host's own folder:** `tool-host/catalogue/<company>/`, the company named by
  its unit's id:
  - `apps/<id>.json`, one record an app (「An app's record」);
  - `sources/<id>/<version>.json`, the source bundle each shared version was shared with (「A source bundle」);
  - `pictures/<id>/<sha256>`, the pictures an app's listing names, but an SVG icon (「The listing」);
  - `seen/<account>.json`, the moment a reader last looked at what was shared with them;
  - `catalogue.lock`, the lock every change to the company's catalogue is made under.
- **Only `bmo-pocket` reads or writes it,** through its `catalogue` verbs (`docs/api.md`, 「The CLI」), and the host's
  call path reads none of it: a received app reaches a session as a personal tool of its receiver's
  (`docs/registry.md`, 「Personal tools」), and nothing else. Whoever issues the sessions judges who may share, see,
  install, turn on and recall an app; the catalogue keeps what they decided.
- **A company's catalogue never names another company's account,** and no verb copies or moves an app from one
  company's catalogue to another's: a verb names the company it acts in, and an app's record stands in that company's
  folder alone. An app good for several companies is asked to be made a platform app (「A promotion」), which ships
  as a platform tool through `put`, never as a copy of the record.

## Kinds

- **An item's kind is read by the file that names it:** `tool.toml`, a personal app; `SKILL.md`, a skill;
  `mcp.toml`, an MCP server; `persona.md`, a persona; `prompt.md`, a system prompt; `voice.toml`, a voice; and
  `memory.toml` standing with none of the others, a memory pack.
- **A bundle is one of three shapes,** and one that is none of them is refused saying so:
  - one item at its root, by the one such file there;
  - several items, each in its folder as `bmo-extension.toml` files them: `apps/<name>/tool.toml`,
    `skills/<name>/SKILL.md`, `mcp/<name>/mcp.toml`, `personas/<name>/persona.md`, `prompts/<name>/prompt.md` or
    `voices/<name>/voice.toml`, the
    folder taking the item's name, with no such file at the root. At most 50; apps and MCP servers share one set of
    names, and each other kind has its own. An item in such a folder that the manifest does not name is refused;
  - a repository written for another coding tool, with no manifest and no item at its root: every
    `skills/<name>/SKILL.md` is a skill of one plugin. It is named by `.claude-plugin/plugin.json`, then
    `.codex-plugin/plugin.json`, then `--name`, and its texts and listing come from the latter's `interface`, then
    the former, then `--name`. The `interface`'s `composerIcon` and `screenshots` are its icon and introduction
    pictures, one that does not hold to their rules left out. One whose `.claude-plugin/marketplace.json` keeps several plugins in folders is
    refused.
- **What has no place here is left out and said:** the events of `hooks/hooks.json`, `commands/*.md`, `agents/*.md`
  and the servers of `.mcp.json` and `.lsp.json`, in a bundle with our manifest or written for another tool. None is
  installed or run.
- **An app's or an MCP server's name keeps its kind:** a later version of the plugin never shares it as the other.
- **A personal app** is as `docs/mcp-host.md`, 「Personal tools」, states: its `tool.toml` read as a personal tool's.
  Its text is the manifest's `[app]` name and description where it names one, else its first entry's title, or its
  name, and description. It asks for what its `[permissions]` names.
- **A skill** is instructions an agent's program reads: `SKILL.md`, opening on front matter, a YAML mapping between
  two lines of `---`, then its body; every other file of the bundle is a reference file of it. The front matter
  holds `name`, the item's name — a lower-case letter, then lower-case letters, digits and `-`, at most 64 — and
  `description`, one sentence saying what the skill does; and may hold `title` and `summary`, texts
  a screen shows it by (「Text in several languages」), and `language`. Its text is `title`, else its name, and
  `summary`, else its `description`. A skill asks for nothing: no network and no secret.
- **An MCP server** is a server an agent's program reaches through its receiver's runner: `mcp.toml`, its `[server]`
  table holding `name`, the item's name in a personal tool's alphabet; `title` and `description`, texts; `language`;
  and `transport`:
  - `local`, a server run on the receiver's PC, confined as a personal tool is: `command`, its words, run in its
    placed folder; and `build`, the shell line its source is built with, where it is built;
  - `remote`, a server reached at an address: `url`, an `http` or `https` address; `auth`, `none`, `bearer` or
    `header`; `header`, the header's name where `auth` is `header`; and `secret`, where `auth` is not `none`, the
    name of the secret each receiver holds in their own secret space. Its value is never in the item, so nothing of
    it is shared.

  A `[permissions]` table beside it reads as a personal tool's (`docs/api.md`, 「`[permissions]`」). What a version
  asks for is that table's, and for a remote server its address's host, with its port where it names one, among the
  network and its `secret` among the secrets. Every other key of either table is refused, naming it.
- **A persona** is a piece of an agent's character, written to stand in the persona of whoever holds the item:
  `persona.md`, its front matter read as a skill's — `name`, `description`, and where given `title`, `summary` and
  `language` — and its body the persona itself. It asks for nothing: no network and no secret. Whoever installs it
  leaves it in the brains of whoever holds a copy and takes it away when the copy goes (agency's
  `docs/person-nodes.md`, 「Shared apps」).
- **A system prompt** is an instruction an agent is given, written to stand in the prompt of whoever holds the item:
  `prompt.md`, its front matter read as a skill's and its body the instruction. It asks for nothing. Whoever installs
  it hands it to the prompt layer that owns the piece it adds, and takes it away when the copy goes (agency's
  `docs/person-nodes.md`, 「Shared apps」).
- **A voice** is a voice an agent can speak with, declared by `voice.toml`; its large files are not in the bundle, and
  whoever installs it fetches them from the maker's repository. It asks for nothing. Every key not named here is
  refused:
  - `[voice]`: `name`, as a skill's; `title` and `description`, texts, and `language`, the one a plain text of them is
    written in; `speaks`, the tag of the language it speaks; `source`, where it comes from, and `license`, the terms of
    its use, both required; and `license_url`, an `https` address;
  - `[reading]`, how it is read after its reference clip: `reference_words`, the words the clip says, required;
    `temperature` and `top_p`, 0.1 to 1; `breaths`, true or false; `gain_db`, -24 to 24; `speed`, 0.7 to 1.5;
    `pauses`, 0.1 to 1; and `names`, each what is `written` with a `latin` or `other` reading, and `address`,
    true or false;
  - `[[file]]`: `name`, `reference.wav`, required, of at most 20 MiB, or `adapter.safetensors`, of at most 100 MiB,
    each once; `path`, from the repository's root; `sha256`, in lower-case hex; and `bytes`;
  - `[origin]`, where it is given: `repository`, `https://github.com/<owner>/<name>`, and `commit`, its 40 hex digits.
- **A memory pack standing alone is an item of its own,** `memory.toml` with no other kind file beside it: the lessons
  are the item, so its `bmo-extension.toml` names and describes it and a pack leaving no lesson is refused.
- **Any kind may carry a memory pack:** `memory.toml` at the bundle's root beside its kind file, which names no kind
  of its own. It holds one `[[memory]]` table a lesson the item leaves with whoever has it — 1 to 20, each `key`, a
  lower-case letter or digit, then lower-case letters, digits and `-`, at most 48, unique in the pack; `type`, `tip`
  or `check`; `text`, the instruction, 1 to 600 characters; when it is needed, by `situations`, broad
  frames, and `matters`, what it is about, each a list of words of 1 to 200 characters, or `always = true` for one
  that stands before every turn, at least one of the three (a pack written with `recall_condition`, one situation in
  words, reads as that situation standing before every turn); and `importance`, 1 to 10, where it is given. Every other key is refused, naming it. The pack is
  instructions for agents written by the maker, so it is read in the review and shown to the receivers and the heads
  beside the permissions, and kept under the source hash like every file. Who issues the receivers' sessions leaves
  it in the brains of whoever holds a copy and takes it away when the copy goes (agency's `docs/person-nodes.md`,
  「Shared apps」).

## The extension manifest

- **A bundle may carry `bmo-extension.toml` at its root,** beside its kind file: the item described as an extension,
  read as it is shared and checked with the rest, each refusal naming what failed. A bundle of one item needs none. It
  holds:
  - `name`: of one item at the root, the name its kind file gives; of items in folders, the plugin's own, a
    lower-case letter, then lower-case letters, digits, `_` and `-`, at most 64;
  - `display_name` and `description`, texts (「Text in several languages」), which stand as the item's title and
    description over its kind file's where given;
  - `publisher`, who the maker publishes as, a lower-case letter, then lower-case letters, digits and `-`, at most 64:
    a name a screen shows, never the account the record answers to, which stays the maker's;
  - `version`, the extension's own version label, at most 64 characters, shown beside the version the share places;
  - `icon`, the path of a PNG, JPEG or SVG file the bundle holds, which a screen shows the item by;
  - `pictures`, the paths of its introduction pictures, in the order they are shown (「The listing」);
  - `icon_name`, an icon the showing screen is told to draw, 1 to 64 lower-case letters, digits and `-`, where the
    item names none of its own; the item's own file is shown where both stand;
  - `categories`, each one of `persona`, `memory-pack`, `system-prompt`, `tool`, `app`, `skill`, `mcp` and
    `voice`, kept and listed under by nothing;
  - `category`, `details`, `links` and `developer`, its listing (「The listing」);
  - `repository`, an `https` address the source is kept at;
  - `engines`, a table of what the extension needs by name, `bmo` the platform's version range, kept as written;
  - `dependencies`, other extensions it needs, each `<publisher>.<name>`, kept with the version; the store installs
    each one with the item and refuses the whole install with a clear reason where one of them cannot be (the agency's
    `docs/person-nodes.md`, 「Installing one」);
  - `pack`, the members of a pack: other extensions this one stands in the store for, each `<publisher>.<name>`,
    installed with it and refused with it exactly as a dependency is;
  - `adult`, `true` where the item is for adults; a screen showing items from strangers marks it and hides it unless
    asked;
  - `[contributes]`, what it puts into the platform, each a list of the bundle's paths by contribution point:
    `tools` or `apps`, a personal app's `tool.toml`; `skills`, a skill's `SKILL.md`; `mcp_servers`, an MCP server's
    `mcp.toml`; `memory_packs`, the bundle's `memory.toml`; `personas`; `system_prompts`; and `voices`.

  Every other key is refused, naming it.
- **Its contributions name the items' files:** each the file of an item at the root or in its folder (「Kinds」),
  under the point its kind is put through — a personal app's `tool.toml` under `tools` or `apps`, a skill's
  `SKILL.md` under `skills`, an MCP server's `mcp.toml` under `mcp_servers`, a persona's `persona.md` under
  `personas`, a system prompt's `prompt.md` under `system_prompts`, a voice's `voice.toml` under `voices` — and the
  root's `memory.toml` under `memory_packs`, wherever the bundle carries it. A file under another kind's point, or an item left unnamed, is
  refused saying so.
- **The catalogue receives nothing itself:** whoever installs an item hands each contribution to the service that owns
  its point (the agency's `docs/person-nodes.md`, 「Shared apps」), and the points an item leaves out are nothing's to
  receive.
- **What it describes is kept with the version** (「A version」): the manifest as read, so a screen shows the item
  by its publisher, its icon, its categories and what it contributes.

## Built-in extensions

- **A built-in extension is the platform's own service described as an extension,** so the store can list it beside
  what people share. It is declared by the service itself: its repository holds `bmo-extension.toml` and its
  deployment declares it once the service answers ready, the way its brain holder line is declared (agency's
  `docs/supervisors.md`, 「A fresh brain's starting lessons」). What stands is one record a built-in, under
  `tool-host/built-in/<name>.json`, beside the companies' catalogues — no company's folder holds it, since it belongs
  to the platform rather than to one company.
- **It is installed by nobody and uninstalled by nobody:** it stands where its service stands. What a person or a head
  decides of it is the app's two settings on the delegation chain, which declaring it makes sure stand — offered and
  on where no link says otherwise — so switching a built-in off is the same setting that gates its screens and the
  tools that stand under its key, held at the person's or the unit's link. `withdraw` takes the record and both
  settings away, and a service's removal calls it.
- **Each record keeps `registeredAt`,** when it was first declared, beside `declaredAt`, the latest.
- **Its manifest reads as an item's does** (「The extension manifest」), with two leaves: it carries no bundle, so its
  `icon` names an SVG file beside the manifest in the service's repository, which declaring reads whole; and its
  `[contributes]` name, rather than point at files, the things the service contributes — the app its screen is, the
  tools' entries, the skills, the servers, the holder line it leaves in every brain. Names are 1 to 64 characters
  from letters, digits, `-`, `_`, `.`, `:`, `/`, spaces and commas, at most 200 in all and 64 a point; a manifest
  contributing nothing is refused.
- **Each thing it names is told by the service's own files beside the manifest,** so the store can say what each
  value is before anybody installs: a tool by the entries its `tools/<name>/tool.toml` serves (each entry's title
  and description), an app by the description of the tool that declares it, else the extension's own for the app
  the extension is, a skill by its `skills/<name>/SKILL.md` front matter's description, and a lesson by its text in
  the holder line `deploy/brain-holder.toml` declares. The record keeps these as `about`, by point and then by name,
  and the lessons its `memory_packs` name as `memories`, as a shared version keeps its memory pack. A thing none of
  them tells is left out of `about`; a manifest is never refused for it.
- **Its key is its name.** A built-in shares the app key of the service it describes, so the store's switch, the
  console's screen gate and the tool host's withholding all ask the same setting; a service whose app is already
  declared is asked of again with the platform's defaults, which are the same. Where it names no `publisher`, it
  publishes as `bmo`, the platform's own.
- **`extension declare`, `extension check`, `extension withdraw` and `extension list` are the words,** the first three
  given the service's `bmo-extension.toml`, which is what names the extension — a withdrawal reads the name there and
  nothing else, so a manifest whose icon no longer stands beside it does not hold a removal up. `check` reads
  and refuses without writing or declaring, for a repository's own guard; `list` prints every record as a JSON array,
  which is how the store reads them (the agency's `docs/person-nodes.md`, 「Shared apps」). In standalone mode
  `declare` and `withdraw` ask no account service, each saying the settings were not declared or left be; in console
  mode an account service or token unnamed refuses both (`docs/api.md`, 「The platform mode」).

## Text in several languages

- **An item's text may be written in one language or several, and none is required:** a share is never refused for a
  locale its text lacks. Each of an item's texts is a plain string or a table of locales out of `ko`, `en`, `ja` and
  `zh-CN` (`docs/api.md`, 「`[app]`」); a plain string is written in the language the item names, else in the maker's
  language, which the share names with `--language`, English where it names none.
- **The record keeps the text by locale:** `titles` and `descriptions` hold each locale the item's title or
  description is written in, and `title` and `description` the maker's language's, else the first the item holds.
  Each new version's share writes the locales its own text holds over what stood, taking their translation marks
  away, and every other locale stays as it stood; a name or description the publisher set (「The listing」) is not
  written over.
- **`text` sets one locale's title and description on the record,** and its long description with `--details`, or
  clears the locale with `--clear`; `--machine` marks it as a translation wrote it, and a text set without it takes
  that mark away, and one so set in the record's own language is the publisher's. The last locale an item holds is never
  cleared, and `title` and `description` follow the maker's language's text where it stands. Whoever issues the sessions decides who
  may set it and fills a locale by a translation when a person asks it to (agency's `docs/person-nodes.md`, 「Shared
  apps」); nothing here translates.

## The listing

- **A plugin's listing is what presents it beside its name and one-line description:** `category`; `details`, the long
  description by locale; `icon`, `{"svg": <text>}`, `{"name": <icon name>}` or `{"picture": <picture>}`, a PNG or
  JPEG; `pictures`, the introduction pictures in order; `links`, `documentation`, `support`, `website` and `privacy`,
  each an `https` address; and `developer`.
- **A picture is `{sha256, type, width, height}`,** `type` being `image/png`, `image/jpeg` or `image/svg+xml`; an SVG
  may leave out its size. Its bytes are kept under their SHA-256 and handed out by `picture` only for a listing that
  names it; an SVG icon stands inline as text.
- **One reader holds every picture to its limits,** wherever it comes from: an icon 512 KiB, or 64 KiB as SVG; an
  introduction picture 2 MiB, or 512 KiB as SVG, at most 8 of them; a side at most 4096 pixels; and the new pictures
  of one edit 8 MiB together. A refusal starts with `picture-unreadable`, `picture-too-large`, `picture-too-many` or
  `picture-missing`.
- **A category says what a plugin is used for,** not what it holds: `files-documents`, `communication`,
  `productivity`, `data-analysis`, `development`, `design-media`, `business-operations`, `research-learning` or
  `utilities`. A plugin naming none is shown with the rest.
- **Each version's manifest writes it,** and the publisher's own words stand over every manifest: `listing`, or
  `share --listing`, takes a JSON file of any of `language`, `title`, `description`, `details`, `category`, `icon`,
  `pictures`, `links` and `developer`. A key left out stays; `null` takes away `details`, `category`, `icon` or
  `developer`; `links` and `pictures` are set whole, an empty list taking all pictures away. A new picture is given
  as `{"data": <base64>}` and one that stands as `{"sha256": <hash>}`, under `{"picture": …}` for the icon. The record's `listed` names what was set, which no later manifest writes over. `listing`
  places no version.
- **A changed source text drops the translations:** where `listing` changes the name, description or long description
  in the record's own language, every other locale a translation wrote is dropped, to be translated again.

## An app's record

- **One JSON object an app, its keys in camelCase,** written whole beside its place and renamed over the old, under the
  catalogue's lock:
  - `id`, the app's name in the catalogue, `<maker>-<name>`, the maker's account and the app's name;
  - `kind`, the kind of the one item its newest version holds, `plugin` where it holds several; a record that names
    none is an app's. What a version holds is read from its `parts`;
  - `listing` and `listed` (「The listing」);
  - `key`, the app's key on the delegation chain (「The app on the delegation chain」);
  - `name`, the plugin's name, which a receiver's copy stands under; `title` and `description`, its text in the maker's
    language (「Text in several languages」);
  - `language`, the maker's language, the locale `title` and `description` are written in; `titles` and
    `descriptions`, the text by locale, each locale it holds; and `machine`, the locales whose text a translation
    wrote rather than a person;
  - `maker`, the account that shared it, and `owner`, the account answering for it now: the maker's until the maker
    leaves (「When the maker leaves」);
  - `unit`, the maker's home unit as they shared it, and `targets`, whom they shared it with, as the issuer judged
    them against the chain (「Targets」);
  - `versions`, every version shared, oldest first (「A version」);
  - `withdrawn`, the moment the owner withdrew it, or null;
  - `installs`, by account, each receiver's copy: `version`, `how` (`self` for one the receiver installed, `unit` for
    one a head's turning on installed), and `at`;
  - `promotion`, the request to make it a platform app, or null (「A promotion」);
  - `sharedAt`, the first share's moment, and `updatedAt`, the last change's.
- **An app's install count is the number of its `installs`.**

## A version

- **Each share places a version of the app's,** named by the version the maker's PC placed the app's build under, so
  the catalogue's version and the PC's are one name. A version shared once is never shared again under that name.
- **What it keeps:** `version`; `sourceHash` (「The source hash」); `permissions`, what the version asks for,
  `network` and `secrets` (「Kinds」); `memories`, its memory pack's lessons as shared, each `key`, `type`, `text`,
  `situations`, `matters`, `always` and `importance`, none where it carries no pack; `parts`, the items it holds, each `{kind, name,
  path, titles, descriptions, permissions, tools, hooks, voice}` — `path` its folder, empty at the root; `tools` an app's
  entries as `{name, title, description}`; `hooks` the events a skill's front matter runs commands on; `voice`, on a
  voice alone, `{speaks, source, license, licenseUrl, files, repository}`, each of `files` `{name, bytes}`,
  `licenseUrl` and `repository` left out where the file gives none; a version kept
  without them is read as holding the one item the record names; `leftOut`, what it holds that is not installed, each
  `{kind, name, path}` (「Kinds」); `extension`, its extension manifest as read, with the
  icon's SVG text as `iconSvg` and its icon name as `iconName`, none where it carries none (「The extension manifest」); `sharedAt`; `review`, the automatic review's report (「The
  review」); and `approval`: `required`, whether a head must approve it before anybody installs it, as the chain said
  for the maker when it was shared, and `by` and `at` once a head did.
- **The newest version is the app's:** a share of a new version notifies its receivers, and each copy moves onto it
  as its issuer decides (agency's `docs/person-nodes.md`, 「Shared apps」).

## A source bundle

- **One JSON object, `{"files": {<path>: <text>}, "pictures": {<path>: <base64>}}`:** `files` holds every text file
  of the app's folder as the maker's PC placed the version, by its path in the folder, its `.git` left out, each as
  UTF-8 text. A path is made of folder and file names alone, so none climbs out of the folder it is written into.
- **`pictures` holds the PNG and JPEG files** and is not kept with the version. A bundle without the key was kept as
  text alone, so a PNG or JPEG its manifest names is passed over; with it, a named file it lacks is refused.
- **What a share checks before anything is kept,** each refusal naming what failed:
  - the bundle reads, and every path is inside its folder;
  - its shape and each item read (「Kinds」): an app's `tool.toml` as a personal tool's (`docs/mcp-host.md`, 「Personal tools」),
    every schema it names a JSON Schema; a skill's front matter; an MCP server's `mcp.toml`; a voice's `voice.toml`;
  - its memory pack reads, where it carries one (「Kinds」);
  - the version is not one of the app's already;
  - a new plugin's key is not another record's (「The app on the delegation chain」);
  - the app is not another company's, which no verb could name.
- **`preview` runs the same checks and keeps nothing,** answering the plugin as a share would record it, with
  `pictureFiles`, the path of each picture of its listing by SHA-256. Whoever
  installs an item from outside the catalogue — from a repository a person names, say — shows what it is and what it
  contributes before anything is shared, so every refusal a share would make is said there first.
- **Nothing is built or run at home.** The bundle is kept as it came: a receiver's PC builds an app or an MCP server,
  and a skill is kept as it is by whoever issues the receiver's sessions.

## The source hash

- **The hash a share records is the receiver's check that what it builds is what was shared,** with no signature: who
  shared it is the account the record names, which the issuer proved.
- **It is the SHA-256, in lower-case hex, of the bundle's files in the byte order of their paths,** each written as
  its path's bytes, a zero byte, its content's length in bytes as decimal digits, a zero byte and its content's bytes.
  The same files give the same hash whatever order the bundle's object writes them in. Pictures are no part of it.
- **`source` reads it back checked:** the kept bundle's hash is reckoned again and the read refused where it is not
  the one recorded, so a bundle changed on disk is never handed out. The receiver's PC reckons it once more before it
  builds (agency's `docs/person-nodes.md`, 「Shared apps」).

## The app on the delegation chain

- **A shared app is an app as any other** (`docs/api.md`, 「An app on the delegation chain」): two kinds,
  `app.<key>.offered` and `app.<key>.on` carrying `personRaises`, declared by `share` with `declaredBy` `pocket`,
  so a head's switch, a person's switch and a lock reach it as they reach a platform app, and a session's issuer
  withholds it as it withholds any app.
- **Its key is `shared-<company>-<maker>-<name>`,** the name's `_` written `-`; where that is longer than an app key
  holds, the name is written as the first twelve hex digits of its SHA-256 instead.
- **Every kind stands on the chain the same way,** so a head turns a skill or an MCP server on and recalls it for a
  unit as they do an app.
- **Its defaults:** not offered and off. The issuer offers it to the maker's company alone, by the platform's rule
  naming the company, which it writes in the platform administrator's name as the platform link's one writer
  (agency's `docs/person-nodes.md`, 「Shared apps」), so no other company's people are offered it however their links
  stand; and the console shows a company's people and heads no other company's shared app, reading the company off
  the key; and it is on for a
  person only where a link says so — the person's own as they install it, or a unit's as its head turns it on there;
  and where a link above a person switched it on, their own link raises the flag and never lowers it
  (`personRaises`).
- **A receiver's copy names the key:** it is put as the receiver's personal tool with `put --owner --app <key>`, its
  pointer naming the app (`docs/registry.md`, 「Put a personal tool」), so the host withholds it as the chain says for
  the receiver. The maker's own app is the maker's personal tool and names no shared key.
- **A share the account service refuses, or in console mode one with no account service or token named, keeps
  nothing** and says why; in standalone mode the settings are not declared and the share is kept (`docs/api.md`,
  「The platform mode」).

## Targets

- **Whom an app is shared with is a list of targets,** each one of `{"team": true}` (the maker's home unit and every
  unit under it), `{"heads": true}` (the heads of the units on the maker's line), `{"person": <account>}`,
  `{"group": <id>}` (a group of the delegation chain), `{"unit": <id>}` and `{"company": true}`. A reader sees the app
  where a target takes them in, and so do its maker and its owner.
- **Which targets a maker may name is the chain's,** as the issuer resolves it for them; the catalogue keeps the
  targets it was handed.

## The review

- **Every shared version, of every kind, is read by a reviewer** as its issuer has one read (agency's `docs/person-nodes.md`, 「Shared
  apps」), and the report is written onto the version with `review`: `state`, `pending` until written, `written` with
  the report's text, or `failed` with why none was written; and `at`.
- **The report is shown to the receivers and the heads** beside the permissions the version asks for; it decides
  nothing by itself.

## Withdrawal

- **`withdraw` marks the app withdrawn:** no new install is made of it from then, and every copy standing goes on as it
  is. A later share of a new version by its owner stands it again.
- **A recall is no withdrawal:** a head's or the administrator's recall is the chain's, the app's `offered` turned off
  and locked at their link, and the issuer takes the copies under it away (agency's `docs/person-nodes.md`, 「Shared
  apps」). The record stays as it is.

## When the maker leaves

- **The app stays in the catalogue, and its owner passes:** `pass` names the account that left and the one taking its
  apps over, its head as the issuer finds them, and every app of the company the leaver owns is the new owner's from
  then. The maker stays the maker.

## When an account or a company is deleted for good

- **An account's removal first passes every app the account owns to a head of the app's company:** the first of the
  company unit's heads who has not left. The maker stays the maker and every copy standing goes on. A company with
  no such head leaves the app with no owner, and the next listing or start passes it once a head stands. Where no
  account service judges, nothing passes.
- **It then uninstalls the account's copies and forgets its seen marks** in every company's catalogue
  (`docs/api.md`, 「The console face」).
- **A starting host passes the apps whose owner stands no longer:** an owner the account service answers 404
  `no-such-user` for, or none. Any other answer says nothing yet, and the host asks again until every owner is judged.
- **An app that passed on from its maker is withdrawn** by its owner, its maker, the administrator, and whoever sets
  its listing.
- **A company's removal takes its catalogue folder whole,** its records, its source bundles and its seen marks.

## A promotion

- **`promote` records the request to make the app a platform app,** by whom, when and with what note, at most one an
  app. `promotions` lists every request of every company for the administrator, who reviews the app's source and, where
  it is to ship, puts it as a platform tool with `put`; nothing of the request moves the record.

## The public index

- **A public index lists plugins anyone published,** apart from every company's catalogue, which it never writes:
  `catalogue index --config <index.toml> --state <listed.json> --out <folder>` writes `<folder>/index.json`
  (`docs/publishing.md`). Each installation reads the file and searches it itself.
- **One entry is one repository,** the head of its default branch: every public repository carrying the list's
  topic, forks among them, that reads as a source bundle and passes `preview` (「A source bundle」). Nothing of a
  repository is built or run. Its texts are untrusted data: a screen draws them as text alone, and the file holds no
  SVG and no picture's bytes.
- **`index.toml`** holds `title`, `topic`, `adult`, the repositories marked for adults, and `[[blocked]]` entries,
  each naming one `repository` or one `owner` and a `reason`, `malicious` or `rules`. Repository and owner names are
  compared with no regard to case.
- **`index.json` is one JSON object of at most 16 MiB,** its moments RFC 3339 in UTC:
  - `format`, 1; `title`; `site`, the list repository's address; `report`, the `https` address of its report form,
    which takes the reported repository as the query `repository`; `topic`; and `builtAt`;
  - `plugins`, each:
    - `repository`, `<owner>/<name>`, and `commit`, the 40 hex digits of the commit read;
    - `name`, at most 100 characters; `kind`, the one item's, or `plugin` for several;
    - `titles` and `descriptions`, each a text by locale (`ko`, `en`, `ja`, `zh-CN`), a title at most 200 characters
      and a description 1,024; `titles` holds at least one, and `descriptions` is empty where the repository describes
      itself nowhere; `language`, the locale a plain text was written in;
    - where given, `category` (「The listing」), `developer`, at most 100 characters, `iconName`, and `icon`,
      `{path, sha256, type}`: the icon file of that commit, which a reader fetches and holds to the hash;
    - `kinds`, the count of its items by kind: `app`, `skill`, `mcp`, `persona`, `system-prompt`, `voice` and
      `memory-pack`, the last counting a memory pack carried beside other items;
    - `stars`, the repository's stars, the measure of popularity; `updatedAt`, the commit's moment, never past the
      run's; and `adult`, true where the maker's manifest, the topic `nsfw` or `index.toml` says so;
  - `blocked`, the entries of `index.toml` as they stand, for a reader to refuse even an address typed by hand.
- **The state file keeps what was read,** so a run reads only the repositories pushed to since: each repository's
  entry without its stars, or why it was refused, and `readAs`, which rules it was read by: one read by older rules
  is read once more. A refused one is read again after seven days. One that could not be
  fetched keeps what stood and is tried again. The file is written where it changed, and after thirty days
  regardless, so the list's repository stays active.
- **A run that cannot search whole writes nothing.** A repository the search leaves out is dropped only where it is
  gone, private, blocked or no longer carries the topic.

## Who sees what

A company's catalogue is judged at each call by the account service; nothing of a person's place or rights is kept.

- A plugin is seen by its maker, its owner, a head of the maker's home unit, whoever a target takes in, whoever
  holds a copy, and a platform administrator, who names the company read.
- The owner of a plugin is the relation `owner` on `pocket/plugin:<company>-<id>`, written from the record; whoever
  holds `editor` there sets its listing.

## The receiver

Items installed for a person are kept by another service, which registers itself with `PUT /item-receiver`
(`{ "address" }`, an `http` address of this machine); the address is kept in `tool-host/receiver.json`. The host
calls it with its own key:

- `POST /installed-items/{account}/{appId}/check`: whether `parts` could be placed.
- `.../place`: the copy moved onto `version`: its `hash`, the bundle's `files`, that version's `parts`, the parts of
  `every` version, the memory pack's `lessons`, and `first` where the account holds no copy.
- `.../remove`, `.../adopt`: the copy taken away, or its items made the account's own (`key`, `every`).
- `.../settle`: the `lessons` and voices held for the account set to the installed copy.
- `GET /own-items/{account}/{kind}/{name}`: the files of an item of the account's own, to share it.
- `POST /review-runs` and `POST /translation-runs`: a model's review of a text, and its translation.

A refusal of the receiver's (status, code and sentence) reaches the caller as it was said, but for a 401, which is
of the host's key and answers 502. The receiver holds to this:

- `place` refuses before changing anything where a computer the parts need is not connected.
- `remove` takes away the items of a copy that need no computer where the computer is away, or says why it cannot.

## Sharing one

A person shares their own items with the targets named, the team and the heads where none is; a target beyond their
share ceiling refuses the whole. It needs `personal-apps.make`. Each item's files come from the receiver's
`own-items`, a persona's from the words asked, which may hold no unfilled `{{key}}`; a copy installed from a plugin
is not theirs to share. The version is kept, offered to the maker's company in the maker's name, and reviewed
through the receiver.

## Installing one

- An install needs `personal-apps.install`, the app's `offered`, a newest version that is approved and not
  withdrawn, and the same of every dependency and pack member not yet held. The receiver checks all of them before
  any is placed; a copy is recorded only once the receiver has placed it, and a first copy nothing recorded is taken
  back.
- An update moves a copy onto the approved newest version. An uninstall turns the app off for the person and takes
  the copy away. A clone makes the items the person's own and drops the copy.
- One account's copy of one plugin changes one at a time.

## Installing from outside

- **A repository** is named by a `github.com` address and, optionally, a ref. A preview reads it and keeps nothing.
  An install reads it again, refuses where the ref no longer stands on the commit shown, shares it into the
  installer's company as their own item aimed at them alone, installs it and pins what it came from to its commit.
  One a public list blocks is not read; one a public list names is installed only where the review of every item
  ends on `Verdict: install`, and stays reviewed at every update. Any other is reviewed once installed. The road of
  a review is named by the calling service or a platform administrator alone.
- **A registry's skill** is shown with its version, source hash and the registry's verdict, and installed by the
  version and hash shown: every file is held to the registry's hash, a version flagged `malicious` is refused, and
  the review must end on `Verdict: install`. A registry is attached or detached by
  `catalogue.registry.<id>.attached`.
- **An update** reads the repository or registry again first and shares what stands now as a new version. A read of
  the catalogue looks upstream in the background where the last look is more than six hours old, a commit being
  followed nowhere.
- The addresses read are the public ones unless `BMO_CATALOGUE_GITHUB_BASE`, `BMO_CATALOGUE_INDEX_BASE`,
  `BMO_CATALOGUE_PICTURE_BASE` or `BMO_CATALOGUE_CLAWHUB_BASE` names another.

## The public lists

The setting names at most ten lists, on or off, and the owners and repositories left out; `GET` and
`PUT /catalogue-lists` read and write it, a platform administrator's or the calling service's own, `null` returning
to the default. A list's file is kept as last read and looked at again after six hours; a list's blocks and the
setting's are honoured by every search, icon and install.

## The settings

The host declares `personal-apps.share-scope`, `personal-apps.share-review`, `personal-apps.install` and each
registry's `catalogue.registry.<id>.attached` as it starts. A kind another unit still declares is left as it is and
declared at a later start.

## Keeping the copies

`POST /catalogue/{account}/keep` brings an account's copies to what the chain and the records say, and answers once
done: a copy no longer offered is taken away, one on an older version is moved where the newest asks for nothing
more, one a unit turned on is installed, and the lessons and voices of the copies are settled. Where the chain does
not answer whether an app is offered, its copy stays. What the receiver refuses stays as it was until the next
keeping.

## Who an item reaches

A head switches a plugin on or off for a unit, and recalls it there; an administrator recalls it at the platform,
which also removes the rule offering it to its company. A version waiting for approval or a withdrawn plugin is
switched on for nobody. The maker's heads approve a version, the owner withdraws, and the owner or a head puts it
forward as a platform app. A built-in extension is switched off or on by a person or a head.

## The handover

`PUT /catalogue-handover` takes the repository and registry origins and the public lists' setting kept elsewhere
so far; it is sent again and again. Which side wins, per item:

- The host holds none, or one it was handed: the row is taken.
- The host wrote its own since: the host's stands, unless the row differs from the one handed before, which is a
  change made where it was kept before: it is taken and logged. A look upstream (`checkedAt`, `upstream`,
  `waiting`) is no change.
- The host removed it: it stays removed, and a changed row is logged.
- The list setting goes by the same rule, its additions, switches and removals merged into the host's own.
- A handover of fewer rows deletes nothing, and a row whose plugin does not stand is counted `missing`. What was
  handed over is kept in `tool-host/catalogue-store/handed-over.json`. A setting no longer handed over at all leaves
  the one taken standing.

## The public lists on disk

Under `tool-host/catalogue-store/`: `lists.json`, the setting (the default stands in `host/src/catalogue/lists.toml`);
`read/`, each list's file as last read; `pictures/`, the pictures read off them, the longest unread dropped past
`kept_bytes`.
