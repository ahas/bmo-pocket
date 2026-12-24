# The registry

## What it is

- **The registry is the list of tools the host serves beside its tools root:** a standalone tool put by a person,
  a service repository's own tool registered by that service's deployment, and an external MCP server registered
  by configuration. All go through the same verb, `bmo-pocket put`, and the host reads them from the same pointers
  (`docs/mcp-host.md`, 「The catalogue」 and 「External servers」).
- **It lives under the data root, in the host's own folder, `tool-host/`:**
  - `tool-host/registry/<name>.json`, one pointer per registered tool;
  - `tool-host/tools/<name>/<version>/`, each placed version of a tool, or of an external server's registration;
  - `tool-host/registry.lock`, the lock every change to the registry is made under;
  - `tool-host/build/`, where a put clones and builds, and is cleared again;
  - `tool-host/owners/<account>/`, each owner's registry of personal tools, of the same layout (「Personal
    tools」);
  - `tool-host/catalogue/<company>/`, each company's catalogue of the personal apps its people share, apart from the
    registry and read by no call (`docs/catalogue.md`).
- **Only the host and `bmo-pocket` read or write these files.** Another unit registers, takes and lists tools
  through `bmo-pocket` alone (`docs/api.md`, 「The CLI」), so the shape of a pointer is this repository's own.

## A pointer

- **One JSON object per tool, its keys in camelCase:** `name`, the tool's name, which is its manifest's; `version`,
  the placed version it points at; `dir`, that version's folder; `origin`, where it was put from (`path:<folder>`,
  `git:<address>`, `name:<name>`, or `path:<file>` for an external server's registration); `service`, the repository whose own tool it is, where a service registered it;
  `owner`, the account whose personal tool it is, in an owner's registry alone; `app`, the key of the shared app a
  received personal tool belongs to, where it is one (「Put a personal tool」);
  and `putAt`, when, in epoch milliseconds. A pointer naming the time `put_at` reads as one naming it `putAt`, and
  is written as `putAt` at its next put.
- **A pointer is written whole or not at all:** written beside its place under a name of its own, then renamed
  over the old one, so the host never reads half of one.

## Versions

- **Each put places a version of its own,** named by the moment it was put and a random suffix, and never writes
  into a version already placed. An upgrade is a put that places a new version and moves the pointer onto it.
- **A version stays while a pointer names it and while anything holds it.** The host takes a version folder away
  only once no pointer names it and no call, server or shared helper started from it still runs, which it looks
  for each time it reads the catalogue, each time a call ends and on its sweep. A take or an upgrade moves the
  pointer off a version and it is taken away that way. A version a name collision with a tools-root tool displaces
  from the catalogue keeps its pointer and its folder, and is served again once the colliding folder goes. So a
  take, an upgrade or a displacement never breaks a call in flight: the call goes on in the version it started in,
  and the next call is answered by the catalogue as it then stands.
- **A record's server or shared helper already running is replaced at the record's next call** that would use it,
  and goes on in the version it started in until the calls it was answering have ended (`docs/mcp-host.md`,
  「Shared helpers」).
- **A version no pointer names when the host starts** is one no call can hold, and is taken away then, under the
  registry's lock, so a put placing a version that moment is never caught between its version and its pointer.
- **No version is taken away while a stopped host stands** (`docs/mcp-host.md`, 「The host's stop」): neither a
  stopping host nor the serving one beside it removes any, since a call of the other may run in it. As the last
  stopped host goes, the serving one takes away what no pointer names and nothing of its own holds.

## Personal tools

- **Each owner's personal tools stand in a registry of their own,** `tool-host/owners/<account>/`, of the registry's
  layout: `registry/<name>.json` one pointer each, `tools/<name>/<version>/` each placed version, `registry.lock`
  the lock its changes are made under. The account is a name of letters, digits, `-` and `_`.
- **A personal tool's version here is a copy of its description alone:** its manifest, its schemas and its manuals,
  which the host lists, describes and checks it by. Its code, its builds and its data stand on its owner's machine,
  under the version of the same name (`docs/mcp-host.md`, 「Personal tools」).
- **Its pointer names its owner,** the account its registry's folder names; a pointer naming no owner, or another,
  is left out and said in the log.
- **A name is the owner's alone:** two owners' registries may each hold a tool of the same name and the same entries.
- **Its versions are kept and taken away as every version is** (「Versions」): a call in flight goes on in the
  version it started in, and a version no pointer names is taken away once nothing holds it, and at the host's start.
- **An account deleted for good takes its registry with it:** the platform administrator's removal unpoints each of
  its tools under its lock and then takes its folder whole (`docs/api.md`, 「The console face」).
- **`put --owner <account> <folder>` places a personal tool's description copy** (「Put a personal tool」); every
  other put places a platform tool.

## Put a personal tool

- **The folder holds the tool as its owner's machine built it:** its manifest and the schemas and manuals the
  manifest names are copied, and, where the manifest names a `[screen]`, the screen's words, layer and index
  (`docs/api.md`, 「`[screen]`」); whatever else it holds is left out, so no code or data of the owner's reaches the
  host.
- **`--version <name>` names the version** the owner's machine placed the tool's build under, so the host's copy and
  the machine's version carry one name and the relay asks for the version the host's copy is placed as; a fresh
  name where none is given. A name is letters, digits, `-`, `_` and `.`, opening on no dot.
- **What is checked before anything is placed,** each refusal naming what failed:
  - the account is an owner's name;
  - the manifest reads, every schema it names is a JSON Schema, and it reads as a personal tool's
    (`docs/mcp-host.md`, 「Personal tools」), what its `[permissions]` names reading as addresses and secrets' names
    (`docs/api.md`, 「`[permissions]`」);
  - none of its entries' full names is held by another of the same owner's tools.
  - where it names a `[screen]`: its `screen/layer.json` names a layer, its `screen/words.json` is an object of
    locales whose trees hold the screen's name alone, its title among it, and its `screen/files.json` names
    `module.js` and every other file by a path inside the folder with a SHA-256.
- **Nothing is asked to be allowed and nothing is declared:** an owner's sessions hold their own tools whole, so no
  capability or grant is checked against an `--allow`, and a personal tool's `[app]` declares no setting on the
  delegation chain.
- **What is placed:** the copy staged as a version of its own, read again as the host will read it, then renamed into
  place and pointed at under the owner's registry's lock, the pointer naming the owner and its origin
  `machine:<account>`. Where a version of the name given stands already — one the owner goes back to that the host
  has not taken away yet — it is read again and pointed at as it stands.
- **`--app <key>` names the app a received tool belongs to:** a personal tool installed from its company's catalogue
  (`docs/catalogue.md`) stands for the shared app the catalogue names, whatever `[app]` its maker's manifest names,
  so its pointer carries the key and the host reads the tool as of that app, withheld where the session's record
  withholds it (`docs/mcp-host.md`, 「Apps」). An app key outside its alphabet is refused; a put naming none leaves
  the tool to its manifest's `[app]`.
- **`take --owner <account> <name>`** removes the owner's tool's pointer, and **`list --owner <account>`** prints
  the owner's tools; with `--json`, each pointer beside its entries — full name, title and description — and its
  permissions.
- **Whoever issues the owner's sessions runs them,** having built the tool on the owner's machine first (agency's
  `docs/person-nodes.md`, 「Personal apps」). The host never reaches the owner's machine to place one.

## Put

- **The source is one of three:**
  - **a local folder,** given by its path;
  - **a git address,** one holding `://`, starting `git@` or ending in `.git`, cloned whole into the build folder;
  - **a bare name,** made into the repository name `bmo-<name>` and put from the source template `--source` or
    `BMO_POCKET_SOURCE` names, `{repo}` in it standing for that repository name; a bare name with no template
    configured is refused. The template names whatever address the deployment's tools are kept at; no address
    stands in code.
- **The tool's folder is the one holding `tool.toml`:** the source itself, a folder or a repository's top.
- **What is checked before anything is placed,** each refusal naming what failed:
  - **the manifest reads,** and every schema it names is a JSON Schema (`docs/api.md`, 「The manifest」);
  - **its name is not another registration's of the other kind:** a tool put without `--service` never replaces
    one a service registered, a service never replaces one put without it, and one service never replaces
    another's;
  - **none of its entries' full names is held by another registered tool;**
  - **every capability and grant it asks for is allowed:** each capability its entries, their bundles and its
    resources name, and each grant its entries name, is printed, and the put is refused naming those no
    `--allow` names;
  - **its schedules are said:** each schedule an entry declares is printed with its pattern, since the host will
    call that entry by itself.
  - **its app's settings are declared:** where the manifest names an `[app]`, its two settings are declared on the
    account service's delegation chain and printed, and the put is refused where they are not taken; in standalone
    mode none is declared (`docs/api.md`, 「An app on the delegation chain」).
- **What is placed:**
  - with a `build` command, the command is run through `sh` in the tool's folder with `BMO_TOOL_OUT` naming the new
    version's staging folder and `BMO_CARGO_TARGET` the registry's own Cargo target folder, and the manifest, its
    schema files and its entries' manuals are copied beside what the build put there, each at its path in the
    tool's folder;
  - with no `build`, or with `--placed` for a folder a service's deployment already built, the folder is copied
    whole, its `.git` left out;
  - the staged version is read again as the host will read it, then renamed into place, and the pointer moved onto
    it, all under the registry's lock.
- **`after_deploy`,** where the manifest names one, is run from the placed version once its pointer stands; a
  failure is said and leaves the tool placed.

## Put an external server

- **`put --mcp <registration>`** registers an external MCP server by its registration file, `server.toml` in any
  folder (`docs/api.md`, 「The registration of an external server」). Nothing is cloned or built.
- **What is checked before anything is placed,** each refusal naming what failed: the registration reads, and each
  manual it names stands inside its folder; its name is not another registration's of the other kind, as for a
  tool; and every capability it asks for is printed and allowed by an `--allow`.
- **No full name is checked against the other registrations':** the server's tools are known only once the host
  lists them, and the catalogue settles a full name two hold, the one read first keeping it.
- **What is placed:** the registration, as `server.toml`, and each manual at its path beside it, in a version of
  its own; the staged version is read again as the host will read it, then renamed into place and the pointer
  moved onto it, under the registry's lock. A put of the same name replaces the registration as an upgrade does.

## Take and list

- **`take <name>`** removes the tool's pointer, under the lock; its versions are the host's to take away once
  nothing holds them. A tool a service registered is taken only with `--service` naming that service.
- **A take is the emergency recall of an app:** its entries leave every session's listings and calls from the
  host's next reading, whatever the delegation chain says, while a call already in hand runs to its end. The
  chain's settings are left as they stand, so a lock written there keeps it off once it is put again.
- **`list`** prints every pointer: its name, its version, where it was put from, the service it is registered
  for where one is, and its entries' full names, or an external server's namespace and address; `--json` prints
  the pointers as they stand.

## What the host does with it

- **The host reads every pointer as it reads its catalogue,** beside the tools root: each pointer's version
  folder is a placed tool named by the pointer, a shared helper where its manifest has a `[helper]` table, or an
  external server where it holds `server.toml` in place of a manifest. A
  pointer whose folder is gone, or whose manifest does not read, is left out and said in the log, as a placed
  folder is.
- **Shared helpers are found here alone:** a helper is registered like any tool, and a tool names the helpers it
  uses by their registered names.
- **The host watches the registry folder and every owner's pointers** as it watches the tools root, and reads the
  catalogue again once the changes settle: a put, an upgrade or a take is served from the next call, with no restart of the host or of a
  session, and changes no running session's prompt (`docs/toolbook.md`, 「Why」).
- **The host tells each put, upgrade and take on its event stream** as it reads it (`docs/api.md`, 「Events」):
  `tool.placed` once the new version is served, naming the tool's namespaces and entries, and `tool.removed` once
  its pointer is gone.
