# The tool host

## What it is

- **One process serves every session's MCP tools:** `mcp-host`, under its own user unit.
- **No session starts a tool server of its own.** A harness reaches the one host, either by an MCP configuration
  naming the host's address and a bearer token, or through the harness plugin, `bmo-pocket mcp`, started with the
  token (「The harness plugin」).
- **The host tells sessions apart by the token alone.** Each token is bound to a tool session's record, in which the
  issuer states everything a call is checked against and everything a tool reads of it: the namespaces, the
  capabilities and the grants it holds, which entries it is shown by name and, where it narrows them, which alone it
  reaches, which apps it does not reach, the owner whose personal tools it holds and where they run, and the
  variables and labels its tools are handed (「The session record」).
- **What a session may do is what its record carries.** In standalone mode the host asks no other unit for it; in
  console mode it asks the account service for a unit's key, a tool's capability rows and, where the record names
  no withheld-apps file, what the session's person holds (「Tokens」). The mode also decides whether `bmo-pocket`
  asks the account service's delegation chain (`docs/api.md`, 「The platform mode」).
- **Every tool is placed or registered as an external server:** a folder holding a built tool and its manifest,
  in any language, which the host reads at run time and whose own executable it runs for each call (「Placed
  tools」), or an MCP server a registration names, which the host connects to and whose tools it lists and
  forwards calls to (「External servers」). No tool is linked into the host, and no list of tools, namespaces,
  capabilities, grants or holders stands in its code.
- **Where a tool comes from is not the host's concern.** A standalone tool is a repository of its own; a tool
  bound to one service stands in that service's `tools/` folder. Both are placed the same way and both are
  registered the same way (`docs/registry.md`), and the host reads every placed manifest alike.

```mermaid
flowchart TD
  Harness[a harness's MCP client] -->|HTTP + bearer token| Host[mcp-host]
  Harness -->|stdio| Plugin[bmo-pocket mcp]
  Plugin -->|control socket + tool-session token| Host
  Issuer[whoever issues a tool session] -->|issue, revoke, with the issuer token| Host
  Held[a held session's declaration] -->|kept issued, its token written beside it| Host
  Host -->|read at run time, again when it changes| Placed[placed tools]
  Host -->|a call, its record on standard input| Exe[a placed tool's executable]
  Exe -->|call-back socket of the call| Host
  Host -->|a schedule due, under a record of its own| Exe
  Host -->|MCP, one connection per registration| External[an external server]
  Console[a console] -->|HTTP + the console token: manifest, screen, reads| Host
```

## Namespaces and capabilities

- **A namespace is whatever a manifest declares:** each entry names the namespace it is shown under, and a record
  names the namespaces its session may use. A harness's configuration lists one server per namespace its record
  names, and the toolbook beside them, so a tool keeps the name its harness calls it by (`mcp__<namespace>__<name>`
  in some), whichever executable answers it.
- **The host serves `/mcp/<namespace>` for every namespace a placed manifest names,** and holds no list of
  namespaces; a path naming none, or one the session's record does not name, is answered 404. A manifest may name a
  namespace no record names yet, and its entries are reached by no session until a record names it.
- **A capability is a name a manifest declares and the issuer grants,** written `<subject>.<word>`: an entry
  declares the capabilities a session must hold to be shown it, and the record's issuer grants them by the same
  name. The host compares names and knows none of them.
- **A tool never names a holder,** and the host never reads what a holder is: a record arrives with its namespaces,
  capabilities, grants and shown entries already resolved by its issuer, so a new holder or a new tool changes only
  its own declaration.
- **An entry for the system alone** is never shown to a session; another tool reaches it through its call-back
  socket, and the system through `POST /tool-calls`, under a record naming its namespace (「The control socket」).
- **Capabilities are held by name** against the record's; a name no issuer grants is one no session holds, so its
  entry is shown to none.
- **What a session holds** is every entry of its namespaces it holds whole — its record holds the entry's every
  capability — and, where it does not, the narrower form a bundle shows the entry in, where its record holds that
  bundle's capability. A bundle's form shows the arguments the entry names for it alone, refuses any other, and acts
  under no grant. A call to an entry the session does not hold is refused as an unknown tool, and a call is held to
  the form the session holds.
- **A record's `entries` narrows all of it:** where the record names them, the session holds and reaches those
  entries alone, by full name, an entry for the system alone among them, and every other entry of its namespaces
  is unknown to it. A record without `entries` reaches every entry its namespaces, capabilities and the system's
  own reach give it.
- **A namespace lists the resident entries it holds; the toolbook lists the booked ones.** An entry is resident
  where the record's `shown` list names it by full name (`docs/toolbook.md`, 「Which tools are resident」), and the
  toolbook, served at `/mcp/toolbook` beside the namespaces, lists, describes and calls the rest by the same
  dispatch a direct call takes.

## Apps

- **An app is a tool, or several, that people may have turned on or off,** each declaring it in its manifest's
  `[app]` (`docs/api.md`, 「`[app]`」): its key, its name, its description, its icon and whether it is offered and
  on where nobody says otherwise. A screen of a unit's console bundle naming the same key is part of the same app.
- **A tool naming no app is part of the system** — the rooms, sending, the brain, the jobs, a node's commands, the
  procedures — and is reached by its capabilities alone; no setting withholds it.
- **Whether an app reaches a person is the delegation chain's,** two settings per app the account service keeps,
  which `bmo-pocket put` declares from the manifest, and `bmo-pocket app` from a unit's declaration file for an
  app that is a screen alone (`docs/api.md`, 「An app on the delegation chain」): offered,
  which a link below can only narrow, and on, which the nearest link decides. An app reaches a person where it is
  both.
- **A received personal tool is of the shared app its pointer names** (`docs/registry.md`, 「Put a personal tool」), in
  place of any `[app]` its manifest names: an app a person shared from their own tools stands in their company's
  catalogue (`docs/catalogue.md`) and on the chain as any app does.
- **The host reads neither.** A session's issuer resolves them for the person the session acts for and writes the
  apps that do not reach them into the file the record's `withheldAppsFile` names, rewriting it as the person's
  settings move; the host reads the file afresh at every listing, description and call, so what the issuer writes
  holds from the session's next request. A file that does not stand or does not read withholds every app, said in
  the host's log; a record naming none is judged as 「Tokens」 says.
- **A withheld app's entries:**
  - are left out of the toolbook's `list`, the control socket's listings for the session's token and the claims;
  - are refused by the toolbook's `describe` and on every road a call takes — by their own name, through the
    toolbook, on the control socket, through a call-back socket and asynchronously — saying the tool is turned off
    by the organisation's settings, before anything runs: 403 `forbidden` on the control socket, a failed tool
    result elsewhere;
  - stay in their namespace's tool list where the record shows them by name, so a session's prompt never moves
    for a setting: the call is refused, and the issuer's next session shows them no more.
- **A call in hand runs to its end;** a withheld app reaches the calls asked after the file says so.
- **An app recalled at once,** for a fault that cannot wait for the settings to reach every session, is taken out of
  the registry (`docs/registry.md`, 「Take and list」): its entries leave every session from the next reading.

## Personal tools

- **A personal tool is a tool of one person's own, run on that person's machine:** its source, its build, its
  versions and its data stand there, and the host holds a copy of its description alone — its manifest, schemas and
  manuals — in the owner's registry (`docs/registry.md`, 「Personal tools」), placed there by `put --owner` once the
  owner's machine has built it (`docs/registry.md`, 「Put a personal tool」). The host lists, describes and checks
  it from that copy, and relays each call to the owner's runner.
- **Its pointer names its owner, and so does the session's record:** a session holds the personal tools of the
  account its record's `ownerAccount` names and of no other account, so another owner's tool is neither listed,
  described nor called for it, refused as an unknown tool. The issuer judges which account a session acts for; the
  host compares names.
- **Its entries stand in the namespace `my`,** which no platform tool's do, and full names clash per owner alone:
  two owners may each hold `my/weekly_summary`, and of two tools of one owner naming the same entry the one read
  first keeps it.
- **It is held whole and booked:** its owner's sessions hold each of its entries whatever capabilities they name,
  the toolbook lists, describes and calls them, and no namespace lists them by name. A record's `entries` narrows
  them as it narrows every entry, and a withheld app withholds a personal tool naming it as any other.
- **It is a tool called a process at a time:** a personal tool is no shared helper, no server and serves no
  resources; it names no helper, and its entries claim no page, keep no schedule, are for no system alone and have no
  bundle. A manifest outside these rules leaves the tool out, said in the log.
- **It may ask for the network and secrets,** by its manifest's `[permissions]` (`docs/api.md`, 「`[permissions]`」):
  addresses by host name and the names of secrets in its owner's secret space. A call of it is refused, saying the
  organisation does not allow it, where the record's withheld-apps file does not let the owner's personal tools have
  what it asks for; otherwise the relay hands the runner the addresses and the secrets' values, read from the
  record's `secretSpace` for that call alone, a secret missing there refusing the call by its name (`docs/api.md`,
  「The runner」).
- **A call is relayed, the host's call contract unchanged** (`docs/api.md`, 「The runner」): the host starts its
  relay, `bmo-pocket relay` beside its own binary (a call is refused, saying so, where the path of its own binary
  does not read), in the tool's placed folder here, in a process group of its own
  and a clean environment of the host's path, home and runtime directory alone, and hands it the call on standard
  input as it would the tool's own executable, the record less its variables and with no call-back socket or helper.
  The relay asks the runner the record's `runner` names to run the version the host's copy is placed as, under the
  manifest's run words, and answers what the tool wrote and how it ended. A record naming no runner fails the call
  saying so.
- **A call whose caller is gone ends on the owner's machine too:** the host ends the relay's process group, as it
  ends every such call's (「The host's stop」), the passage closes, and the runner ends the tool's process.
- **The issuer's view, the console's and the event stream leave personal tools out:** they list the platform's
  catalogue, which holds no owner's tool.

## Personal screens

- **A personal tool may carry a screen of its own,** declared by its manifest's `[screen]` (`docs/api.md`,
  「`[screen]`」): a console bundle built on the owner's machine with bmo-ui's bundle build, which a console attaches
  for its owner alone as a bundle that differs per reader (bmo-ui's `docs/console-bundles.md`). Its module and files
  stand on the owner's machine beside the tool's build; the host's copy holds the screen's words, the layer it was
  built on and its index of files, which it lists the screen by.
- **Its names are its tool's:** the bundle's name, which is its words' namespace, is `my-` and the tool's name with
  each `_` written `-`, and its routes stand under `/my/` and the same, so two owners' screens of one name are each
  their own and none stands where a unit's screen does.
- **It is reached under a session acting for its owner,** on the control socket's app face (`docs/api.md`,
  「Personal screens」): the screens of the personal tools the session reaches, a file of one by the digest of its
  index and its path, and a call of one of the tool's own entries. A withheld app's tool and an entry the record's
  `entries` leaves out are reached by none of them.
- **A file is relayed from the owner's machine and checked at home:** the host asks the record's runner for the file
  and answers it only where its bytes are the ones the index at home names, so what a digest names never changes,
  and a console may keep it for good.
- **It has no server behind it:** what its screens read and write is its tool's calls, under the same record and the
  same checks as any call of the tool, so the screen reaches nothing its tool does not.
- **Its owner's machine switched off** leaves the listing standing from the copy at home, saying the runner was not
  reached, and refuses its files, so a console can say the screen cannot be opened rather than draw one that cannot
  read its data.

## The session record

- **Issued before the session starts,** over the host's control socket with the issuer token (「Tokens」). The
  issuer posts the record to `POST /tool-sessions` and the host answers the tool session with a fresh token; a record
  it cannot read, or one naming a field it does not know, is refused with why. `DELETE /tool-sessions/<token>`
  revokes one. The record's fields are stated in `docs/api.md` (「The session record」).
- **What it holds:**
  - `holderName`, who holds the session, a name a tool may read and the host never interprets;
  - `namespaces`, the namespaces the session may use;
  - `capabilities`, as the issuer resolved them for the holder;
  - `grants`, the resources the session may act on (「Grants」);
  - `shown`: the full names of the entries its namespaces list by name; a record without it is shown none by name,
    and every entry it holds stands in its toolbook;
  - `entries`: the full names of the only entries it reaches, where the issuer narrows it so; the host alone checks
    it, so the record a tool is handed leaves it out;
  - `variables`, handed to every call's environment, and `variablesFile`, a file read afresh at every call and
    laid over them, so an issuer whose values move while the session stands rewrites the file rather than the
    record;
  - `withheldAppsFile`, a file naming the apps the session does not reach, read afresh at every listing,
    description and call (「Apps」); the host alone checks it, so the record a tool is handed leaves it out;
  - `ownerAccount`, the account the session acts for, whose personal tools it holds, `runner`, where they run, and
    `secretSpace`, the folder their secrets are read from (「Personal tools」); the host alone reads `runner` and
    `secretSpace`, so the record a tool is handed leaves them out;
  - `labels`, the issuer's own metadata, handed to every call inside the record;
  - `expiresAt`, from the `ttlMs` the issuer asked for, and `createdAt`.
- **Where it is kept:** one file per record in `tool-host/sessions/` under the data root, readable by the host's
  user alone, named by the SHA-256 of the token rather than the token. The host reads them at start, so a restart
  of the host costs no session its tools.
- **How it ends:**
  - a record with an `expiresAt` lapses then: the host refuses its token from that moment and drops it at its next
    sweep, so an issuer that died leaves nothing standing;
  - a record with none stands until the issuer revokes it;
  - a held record stands while its declaration does (「Held sessions」);
  - what a record's tools keep for it ends with it (「What a record's tools keep」), and so does every call in hand
    under it (「The host's stop」).
- **What a call reads per call** — the record's `variablesFile` among it — is read afresh on every call. Nothing of
  one record is ever visible to a call made with another token.

## Tokens

- **The control socket takes a bearer token on every route,** of one of three kinds (`docs/api.md`, 「The control
  socket」).
- **The issuer token** is the host's own: a random token in `tool-host/issuer-token` under the data root, or in the
  file `--issuer-token-file` names, readable by the host's user alone. The host makes it at its first start where
  none stands and reads it at every start. Whoever issues tool sessions reads it from that file, so reaching the
  file is what makes an issuer. It issues and revokes tool sessions, as a unit's key editing the host does, and it
  reads the whole catalogue and every schedule.
- **A tool session's token** reaches what its record holds and nothing else: its namespaces, the entries its
  capabilities open there, calls and claims under its grants, and the schedules of those entries. The tools face
  takes this kind alone.
- **No session can widen itself.** A session's token can issue nothing, so the only records standing are those the
  issuer wrote.
- **The console token** reaches the console face alone (`docs/api.md`, 「The console face」): a random token in
  `tool-host/console-token` under the data root, or in the file `--console-token-file` names, readable by the
  host's user alone and made at the first start that opens the face. It reads what the issuer token reads, cancels
  a call still running and removes what a deleted account or company kept, so a console holding it can never issue
  a session or call a tool.
- **A unit's key** is the third road, in console mode: the file `env/identity/pocket.token` under the data root is
  the host's own, and the key of another unit as its bearer is asked of the account service (`POST /callers/check`),
  which answers the unit the key belongs to and whether it holds the relation the route asks on `pocket/host:root`.
  A read asks `viewer`, any other call `editor`, and a removal on the console face `admin` of the person the console
  names, which the unit must act for. A key whose unit does not hold the relation is refused 403, and one no unit
  has, or one the account service could not be asked of, 401. The answer to a key let in on the control
  socket, the console face or the catalogue routes carries `Key-Taken: 1`, a refusal that is the person's included,
  unless it refuses the key for what it holds, so a caller reads a 403 carrying it as no refusal of the key. Both
  older tokens go on being taken beside it.
- **The host's relations** stand in `relations.toml` at the repository's root, compiled in and declared to the
  account service once it answers, in a task apart from the start. They name the units that call the host, who may
  hold a session, and the shared toolbook, which a request with no `Authorization` header reads where the file gives
  `public:anyone` its `viewer`. A put writes its tool's service as a member of each capability the tool names
  (`pocket/capability:<capability>`), and a personal put its owner as the owner of their tools
  (`pocket/personal:<account>`); the host writes the rows of what is registered already at its start and as it reads a tool, an external
  server's among them. The service is the one the tool is registered for, and the host itself (`service:pocket`)
  for a tool put by hand.
- **A row the account service did not take is owed, and the running host writes it.** A put runs in a process of its
  own, so the host cannot be told that a row failed; it owes every row the catalogue names that it has not written,
  from its start and from each reading that places a tool, and writes them in a task of its own. A row the account
  service did not answer for, or refused for now (5xx, 408, 425, 429), is written again after a pause that starts at
  5 seconds and doubles to 60; any other 4xx is said once and dropped. A call whose row is owed writes the owed rows
  once before it refuses, so a tool registered while the account service was down is not refused until a restart.
  A row written, or dropped, is not written again in the run, so a row the account service later takes away stays
  away. The same holds for the owner rows of personal tools.
- **A call is judged by those rows too.** In console mode, before a tool of a service runs for a call, a claim or a
  resource, the host asks the account service (`POST /relations/check`) whether the tool's service is a `member` of
  `pocket/capability:<capability>` for each capability the call needs: the entry's own, or the bundle's in the
  bundle's form, or the resources' of a tool serving them. A capability with no row, and an account service that
  does not answer or is not named, refuse the call (`forbidden`, 403, or a failed tool result on the tools face); a
  call is never let through unasked. A personal tool is asked no row: its owner holds it as their own. Standalone
  mode asks nothing. A take leaves the rows, since another registration of the service may name the same capability;
  a row with no tool opens nothing, since a call needs a tool to run.
- **Where a record names no withheld-apps file,** console mode asks the account service what the session's person
  holds: the apps they may reach (`viewer` on `pocket/app:<key>`) and their personal tools and the reach of them
  (`owner` on `pocket/personal:<account>`). A record naming no account, an account that is no person by number, and
  a person the account service does not answer for hold none. Standalone mode asks nothing and judges as before.
- **A held session's token** is a tool session's token like any other, kept by the host itself in a file beside
  its declaration (「Held sessions」).
- **Every token the host mints is written `sk-bmo-` and 32 random bytes in lowercase hexadecimal,** the issuer
  token, the console token and each tool session's alike, so the shared secret shapes (bmo-chat's
  `docs/secret-shapes.md`) find it by its prefix wherever it is written. The host compares a token whole, so one
  minted before the prefix goes on working until it is made anew.
- **A token is made anew as follows:**
  - the issuer token: remove `tool-host/issuer-token` under the data root and run
    `systemctl --user restart bmo-mcp-host.service`; the host writes a new one as it starts, and an issuer that read
    the file only at its own start is restarted to read it again;
  - the console token: remove `tool-host/console-token` under the data root, run
    `systemctl --user restart bmo-mcp-host.service`, put the new token in place of the old one on the
    `POCKET_TOKEN` line of `env/web-console.env`, which the install wrote from the file, and restart the console
    that reads it (`systemctl --user restart bmo-web.service`);
  - a tool session's token is never made anew: its issuer issues a new session and revokes the old one, and a
    held session's is issued afresh within one beat once it is revoked (「Held sessions」).

## Held sessions

A process that calls entries for as long as it runs, and has no issuer of its own to hand it a session, holds one the
host keeps: a console's server calling an entry for the system alone, say. The deployment declares it, the host
issues it and keeps it standing, and the process reads its token from the file the host writes.

- **A declaration is one file in `tool-host/held/` under the data root,** `<name>.json`, holding the record as
  `POST /tool-sessions` takes it, without `ttlMs` (`docs/api.md`, 「A held session」). The name is the deployment's
  and the host reads nothing into it.
- **The host keeps every declaration issued,** as it starts and on every beat of its sweep until it is asked to
  stop: where `<name>.token` beside it names a standing session issued from that record, nothing changes; where it
  names none, or one issued from another record, the host issues the declared record, standing until revoked, writes
  its token into `<name>.token`, readable by the host's user alone, and revokes the session the file named before.
- **The token therefore stays while the declaration does,** across restarts of the host and of the process
  holding it; a declaration changed, or a held session revoked by hand, is issued afresh within one beat, and a
  holder that reads the file at its call finds the new token there.
- **A declaration taken away takes its session with it:** a `<name>.token` whose declaration no longer stands has
  its session revoked and the file removed at the next beat. A declaration that does not read, or that names
  `ttlMs`, is left as it stands, named on standard error, and issues nothing.
- **What the token reaches is what its record says, and nothing else:** the routes a tool session's token takes, on
  the control socket and the tools face, held to the record's namespaces and, where the declaration narrows it so,
  to the entries its `entries` names. It can issue nothing and the console face refuses it, so a declaration
  naming `entries` gives its holder those entries and no more.

## Transport

- **Streamable HTTP, stateless.** The host keeps no MCP session id: every request stands alone and is known by its
  bearer token. A host restarted between two calls is never noticed by the harness, since there is no protocol
  session for it to lose.
- **A configuration names each server by its URL and an `Authorization` header of `Bearer ${BMO_MCP_TOKEN}`,**
  which a harness expands from its own environment, so no token is written into a configuration file. A client that
  takes the bearer token from a named variable is handed `BMO_MCP_TOKEN` as that variable.
- **A call takes as long as its tool does.** The host keeps no clock on a call, so a client is told to wait on a
  call as long as it can be told to; how each harness is told so is its issuer's.
- **The protocol revision a client negotiates may refuse a result that does not say enough:**
  - every result the host builds says it is complete (`resultType`);
  - a listing or a resource read also says how long it may be kept and by whom: never past its answer, and by the
    asking session alone, since a placement can change it at any call and what a session is shown is its
    record's;
  - a client on an earlier revision is answered without the completion mark.
- **The host listens on the loopback address only,** on the port `--port` or `BMO_MCP_HOST_PORT` names, and on
  3290 where neither does; 0 takes any free port.

## When the host is not there

- **An issuer asks the host for the token before it starts a session,** and refuses to start it where the control
  socket does not answer, so no session is started without its tools. A configuration naming a server that does
  not answer costs a harness its tools in silence; the token request is the refusal the harness never gives itself.
- **A placed tool that fails a read or a call** fails that one alone, named in its answer: the next starts its
  executable afresh.

## The host's stop

- **Asked to stop, by `SIGTERM` or `SIGINT`, the host takes no new call and ends none it holds.** Every listening
  socket is given up at once, the control socket's file and each port's socket removed before they close, so a new
  request on any face is refused at its connection and a host started next takes the same port and paths; no
  schedule is called from then on. Every call already taken runs to its end, or until its caller is gone (below), however long that takes,
  with no clock on the wait:
  - a request in flight on the tools face or the control socket, answered before its connection closes;
  - a placed tool's process, a server tool's call and a stdio or streamable HTTP external server's call, its server
    and its connection standing until the call has answered;
  - a call a call in hand makes through its call-back socket, which stands as long as that call does;
  - an asynchronous call, as far as its answer kept, its end kept with its wake owed and the wake asked once; a
    wake still owed then is not waited on, since the serving host asks it again (`docs/api.md`,
    「Asynchronous calls」);
  - a scheduled call.
- **A stopping host stays reachable on a socket of its own.** Every host stands `hosts/<instance>.sock` beside the
  control socket, mode 0600, until it has nothing in hand. It takes the issuer token alone, on `GET /calls`,
  `POST /calls/{id}/cancel` and `POST /uses/{id}/cancel`.
- **The serving host lists and cancels what the stopped ones still hold.** It reads every other socket of that
  folder before it serves and each second after, keeps the calls each names, and takes away a socket that refuses
  the connection. A cancel of a call it does not hold itself is handed to the host that does.
- **Two hosts share one data root.** While a stopped host stands, no tool version is taken away
  (`docs/registry.md`, 「Versions」). A stopping host keeps no held session issued, and each second closes every
  session whose record's file is gone, one the serving host revoked, which ends that session's calls.
- **Idle connections and the event streams end at once,** so they hold nothing back.
- **After the last call the host ends what it keeps, then exits.** Each record's servers and shared helpers end as
  they do at a revocation, a helper asked by `SIGTERM` and waited on, and each external server's connection is
  ended. The records stay on disk, so the host started next serves the same tokens.
- **The unit's main process is a launcher,** `mcp-host stand <serve's words>`, which runs `serve --under-launcher`
  as its child with one end of a socket pair as its standard input. Asked to stop, the launcher shuts its end, as its
  death would, and the host stops. The host closes its own end once every listening socket is given up and no call
  taken up again is still its own to run, so the launcher ends with success and the next host starts while this one
  still ends what it holds. A host that closes its end unasked has died, and the launcher ends with failure.
- **The unit's stop reaches the launcher alone:** `KillMode=process` sends `SIGTERM` to the main process and no
  other and leaves the rest of the control group running, and no stop timeout stands, so neither the stopped host nor
  a call's process is ended by systemd.
- **A call that waits on what stops the host declares it.** Such a call would wait on its own host's stop, which
  would wait on it in turn. An entry's `ends_at_stop` (`docs/api.md`, 「The manifest」) says its calls do not hold
  the stop: at the first moment of the stop the call's process group is ended and the call answers as failed,
  saying the host stopped. What the call started outside its group goes on. Nothing else is ended by a stop.
  An asynchronous call of an entry that also declares `idempotent` is not answered at the stop: the serving host
  takes it up again (`docs/api.md`, 「Asynchronous calls」).
- **A call whose caller is gone holds nothing.** Where what asked a call goes before the call answers, the host ends
  the call's process group at once and lets go of the call, so it no longer holds the stop or counts in
  `callsInHand`. An entry's `unbounded` changes none of this. The host learns its caller is gone on each road:
  - on the tools face, from the request's connection: a harness whose process ends closes it, as does a client
    that gives the call up, and the protocol's request is cancelled with it;
  - on the control socket, from the request's connection, the same way;
  - through a call-back socket, from the call that holds the socket: a call made through it ends as that call
    ends;
  - an asynchronous call stands beyond any connection, so it learns it from its record alone, below; it is kept
    `cancelled` and its wake is owed as any end's is (`docs/api.md`, 「Asynchronous calls」);
  - on every road, from the record it runs under: revoked by its token or its id, or lapsed, every call under it
    ends at once. An issuer revokes a session's record as the session's harness ends, so a call left by a harness
    that died ends with the record.
- **A call ended for its caller answers that it was cancelled because its caller is gone,** as a failed call: a
  control request whose record went mid-call is answered `tool-failed` saying so, and on a connection that closed
  nobody is answered. A placed tool's server or an external server asked the call is let go of it and goes on,
  ending with its record as it always does; what the call started outside its group goes on as well.
- **`callsInHand` on `GET /health` says what is in hand:** the tool processes and external servers the serving host
  is asking now, which its stop would wait on, and those the hosts stopped before it are still ending; each call,
  claim and resource read one, a call through a call-back socket counted beside the call that made it, and a call of
  an `ends_at_stop` entry left out. `inHand` names each of them, oldest first: the id, `<host instance>-<number>`,
  the entry it asks, or the tool for a resource listing or read, the holder of the record it runs under, when it
  started, and `stopping`, whether its host was asked to stop.
- **The issuer cancels one call in hand by its id,** `POST /calls/{id}/cancel` on the control socket or
  `bmo-pocket cancel`: the call ends as one whose caller went does, its caller is answered that it was cancelled by
  the issuer, with the reason where one is given, and an asynchronous call is kept `cancelled`. Every other call
  goes on.
- **A call answers as its process ends.** What the process started may hold its output open; the output is read for
  one second more, the call answered from what was read, and the descendant left running.
- **A deployment waits for no call in hand.** The restart stands a few seconds however long a call still runs; a
  session's turn, a job and a harness between two calls hold nothing, since no protocol session stands to lose.
- **A harness that calls during the restart** has its connection refused and retries as its MCP client already does
  for a server not answering. A call in hand reaches other tools through its call-back socket; the control socket
  refuses it as it refuses anyone until the next host is up.

## Placed tools

### The catalogue

- **Read from every placed folder the host is given:** the folders under the tools root `--tools` names, where it
  names one — each tool folder's `.placed/` — and the placed version of every tool the registry holds (`docs/registry.md`); and
  from the tools every external server the registry holds last listed (「External servers」). A folder
  under the tools root whose name starts with `_` is no tool. A registered manifest with a `[helper]` table is a
  shared helper (「Shared helpers」); one under the tools root is left out, since helpers are found through the
  registry alone.
- **Only a placed folder is read.** It is what a deployment or `bmo-pocket put` places; the source a placement is
  built from is never read by the host.
- **Read again when it changes:** the host watches the tools root and the registry with the `notify` crate, and
  once no change has come for the settle time — 300 ms, or what `--settle-ms` names — it reads the whole catalogue
  again and puts it in place at once. Every listing, `list`, `describe` and call answers from the catalogue as it
  then stands, so a tool placed, replaced or taken away is seen with no restart of the host or of a session.
- **A flip is a change like any other:** a watched folder is named as given, never resolved once for all, and the
  directory each link on its path stands in is watched as well. Once the changes settle, where the folder's real
  path now lies elsewhere — a deploy tree's link flipped onto a new release — the host watches the new folder in
  place of the old and reads it.
- **A call keeps the tool it started with.** A call holds the placed tool it was dispatched to until it answers,
  and a registry version is taken away only once no pointer names it and no call, server or shared helper started
  from it holds it, so a tool replaced, taken away or displaced by a name collision mid-call never breaks the call
  (`docs/registry.md`, 「Versions」).
- **A manifest that does not read leaves its tool out,** said in the host's log with why, and every other tool goes
  on being served. It does not read where:
  - it is not a manifest, or names a field the manifest does not have;
  - it speaks a protocol version the host does not;
  - its name is not its folder's, or it has neither an entry nor resources, or a helper's has entries;
  - an entry has no description, or asks for no capability without being for the system alone;
  - an entry's schema file is missing, or is not a JSON Schema;
  - an entry's manual is named by a path leaving the tool's folder, resolves outside it through a link, or does
    not stand there;
  - an entry's full name is one another tool already holds; of two tools, the one read first keeps it, the tools
    root's in name order before the registry's in name order;
  - a registered tool's version folder is gone;
  - an external server's registration does not read, or its tools are not yet listed.
- **Each reading is said in the log,** with how many tools and helpers it placed.
- **Each reading tells what it changed on the event stream** (`docs/api.md`, 「Events」): a tool it serves that the
  last reading did not, or in another placed version, as `tool.placed` with the entries a session can be shown;
  a tool whose pointer or folder is gone as `tool.removed`. The first reading of a run tells nothing, and a tool
  that only fails to read, or whose server's listing is lost, stays told as it was, since its pointer stands. The
  host names no reader of the stream: whoever reads it turns it into what its own readers are told.

### The manifest

- **`tool.toml`, read by the tool contract crate `bmo-tool`** (`sdk/contract/`), which the host and `bmo-pocket`
  both link. Its schema is stated in full in `docs/api.md` (「The manifest」).
- **How a tool is written, tested and put** is `docs/authoring.md`, with an example tool in each of Rust,
  TypeScript and Python under `examples/`.

### A call

- **A call:** one process per call, in a process group of its own, started in the placed folder and handed one
  JSON object on standard input — the protocol version, the kind `call`, the entry's full name, its arguments, the
  session record, the path of the call's call-back socket and the socket of each shared helper the tool names, and,
  for a call a host takes up again, `first_asked_at`, when it was first asked in epoch milliseconds. It
  answers one JSON object on standard output, the protocol's tool result, and ends; what it writes on standard
  error goes to the host's log.
  - An exit that is not clean, or an answer that does not read as a tool result, is a failed call, named with its
    exit and the last lines it wrote on standard error.
  - A call waits for its process to answer and end, however long that takes: the host keeps no clock on it, and a
    `timeout` or `unbounded` a manifest still carries is read and given no effect, so an unbounded call ends with
    its caller as any other does.
  - A call whose caller is gone before it answers — a control request or a session's request closed, the call
    holding its call-back socket ended, its record revoked or lapsed — has its process group ended
    (「The host's stop」), so a caller's cap or stop reaches every process the call started.
- **A server:** a process speaking MCP over standard input and output, started at a record's first call of the tool
  and handed, in its `BMO_TOOL_START` variable, the same object less the call — the protocol version, the record,
  its call-back socket and its helpers' sockets. Each call is a `tools/call` of the entry's name; the server ends
  with the record. Its start and each call wait for the server's answer; a call that fails ends the server, and the
  record's next call starts it again. A call that finds the tool placed anew, or a helper of its replaced, starts a
  server in its place, and the one before ends once its last call has answered.
- **A clean environment,** each layer laid over the one before it: the host's `PATH`, `HOME` and `XDG_RUNTIME_DIR`
  and each variable `--pass-env` names from the host's own environment; the record's `variables`; the object its
  `variablesFile` holds, where the file stands and reads as an object of strings, a file that does not being said
  in the host's log and adding nothing; and the host's own `BMO_TOOL_START` or `BMO_SCHEDULED_AT` where the call has
  one. No other variable of the host's reaches it, and the token is never handed to a tool.
  The deployed unit passes `BMO_DATA_DIR`, so the tools a record of slots alone calls, which can name no
  variables, still find the data root.
- **The call-back socket is the call's alone,** bound under `calls/` beside the control socket and taken away as
  the call ends; a server's stands as long as the server. One JSON object is asked on one line and one answered:
  - `call`: an entry by its full name, with its arguments, dispatched under the same record through the same
    schema, capability and grant checks as a session's call, so a tool reaches another only as far as the session
    it serves could; an entry for the system alone is reached this way too;
  - `claim`: an address, answered with the entry that claims it among those the record holds and the arguments it
    reads that page with, or with none: each entry whose manifest claims the address's host is asked, one after
    another.
- **A claim request** is a call of kind `claim` handed the address, which the entry's executable answers with the
  arguments it reads the page with, or with none. No shared helper is started for it: a claim reads the address
  alone.
- **Resources:** a tool whose manifest declares them is asked, by the kinds `resources_list` and `resources_read`,
  for the sessions holding what they ask; its namespace lists every such tool's, and a read is answered by the
  first tool that holds the address. Where none does, the read is refused with the reason the last tool asked
  gave, or as not found where none gave one.
- **An entry is booked unless its record's `shown` names it:** the toolbook lists, describes and calls it
  (`docs/toolbook.md`), and a direct call by its own name is answered as a booked tool's is.

### Shared helpers

- **A shared helper is a process a record's calls share,** placed and registered like a tool, with a `[helper]`
  table in place of entries. A tool names the helpers its calls use, by name.
- **Started at the record's first call of a tool naming it:** its run command in its placed folder, in the clean
  environment of a call, handed on standard input the protocol version, the kind `helper`, the record and the
  socket it is to listen on. The host waits for its first line on standard output, or for it to end without one,
  which says it listens there, and hands that socket to every call of the record naming the helper; what it writes
  after goes to the host's log.
- **Ended with the record:** asked to end by `SIGTERM` and waited on until it has closed what it holds and ended,
  then whatever it left standing in its process group ended and its socket taken away. It ends so at the record's
  revocation, its lapse, or the host's stop once its last call has ended (「The host's stop」), and a helper ends
  with the host by the parent-death signal where the host itself is gone. One a newer took the place of ends the
  same way, once the last call handed its socket has answered.
- **A helper placed anew answers from the next call,** of the records already running too: that call starts the
  newer one and is handed its socket once it listens, while the calls in flight keep the one they were handed.
  Where the newer one does not start, the call fails saying why, and the next call tries again. What the replaced
  helper held in memory is not carried over.

### External servers

- **An external server is an MCP server registered by configuration** (`docs/api.md`, 「The registration of an
  external server」): a command the host starts and speaks to on standard input and output, or a streamable HTTP
  address with its headers and token file; the namespace its tools are listed under, the capabilities a record
  must hold to be shown them, which of `call` and `act` reaches a tool its annotations do not mark, and a
  manual for any of its tools. Nothing is built for it: `bmo-pocket put --mcp` places the registration and
  the manuals it names (`docs/registry.md`).
- **Its tools are entries like any placed tool's.** The host reads each listed tool as an entry under the
  registration's namespace and capabilities (`docs/api.md`, 「How a listed tool reads as an entry」), so the
  namespaces and the toolbook list, describe and call them through the same dispatch, under the same schema,
  capability and residency rules, and `reachedBy` follows the read-only hint as it does for any entry.
- **One connection per registration, shared by every record.** The host connects when it reads a registration
  with no connection standing, asks `tools/list` for every page, and keeps the connection for the calls of every
  record. So no record's variables, labels, call-back socket or shared helpers reach the server, and it holds
  nothing of one record for that record alone.
  - A stdio server is started in the registration's placed folder, in its own process group, with a clean
    environment: the host's `PATH`, `HOME` and `XDG_RUNTIME_DIR`, and the registration's `env` laid over them. Its
    connection is ended at the host's stop once the last call has ended (「The host's stop」), it ends with the host
    by the parent-death signal where the host itself is gone, and what it writes on standard error goes to the
    host's log.
  - A streamable HTTP server is sent the registration's headers and, where it names a token file, the file's text
    as its bearer token, read afresh at each connection.
- **Its tools join the catalogue once listed.** A listing that differs from the last one has the catalogue read
  again; a server that says its tool list changed is listed again. A registration with no listing yet stands out
  of the catalogue, said in the log with why, and is tried again at each reading and every 30 seconds while it
  stays unlisted. A listing runs beside the reading of the placed tools and never holds it back, and a server whose
  listing is still under way is not asked again until it answers.
- **A call is a `tools/call` of the tool's own name,** as the server listed it, on the registration's connection,
  waiting for the server's answer however long it takes; its result is answered unchanged. Connecting and listing
  wait for the server the same way. A call that fails on the connection — the server gone or unreachable — ends
  the connection, and the next call or reading connects and
  lists again, so a server that died is started again on demand. An error the server answers in the protocol
  fails that call alone and leaves the connection standing.
- **A registration taken or replaced** leaves the catalogue at the next reading, and its connection ends once no
  call holds it, as a placed version is taken away once nothing holds it.

### The control socket

- **Its routes read and call the catalogue for a token** (`docs/api.md`, 「The control socket」): the issuer token
  sees every namespace, entry and schedule, those for the system alone among them, and a tool session's token what
  its record holds. A call through `POST /tool-calls` is made under the token's record, as a session's call on the
  tools face is, and reaches an entry for the system alone of the record's namespaces too.
- **The control socket answers its refusals by status,** in the common error shape: a call the host refuses or
  that fails before the tool answers is a non-2xx status naming why, where a session's call on the tools face is
  answered the same refusal as a failed tool result for its model to read.
- **It serves the paragraph on finding and using tools** that a session's system prompt carries, as text on
  `GET /discipline` (`docs/toolbook.md`, 「The rules a prompt carries」): the session reaches tools it does not hold
  by name with `bmo use`.
- **Each tool member carries its icon,** and `GET /schedules` where each schedule stands, so a reader needs no
  second route for either.
- **The issuer reads the sessions standing and the external servers:** `GET /tool-sessions` answers each record's
  holder, reach and times, never its token or a variable's value, and `GET /servers` each registration the host
  read with whether its server's tools are listed and why not.
- **A session says which of its servers connected:** each namespace, and the toolbook, whose `initialize` or
  `tools/list` the tools face answered under the session's token, with when it first did, kept in memory since the
  host started and dropped with the record. `GET /tool-sessions/{token}` answers it for one session, so an issuer
  that launched a harness reads which servers of its configuration never connected.
- **The issuer reads the event stream,** `GET /events`, where each reading of the catalogue tells the tools it
  placed and removed (「The catalogue」).

### The console face

- **The host's screen is a console bundle** it serves itself (`docs/api.md`, 「The console face」): a console reads
  its manifest, loads its module and relays the screen's reads on a loopback port of the face's own, opened where
  the deployment names one. The screen shows the catalogue, the schedules, the sessions standing and the external
  servers, read as the issuer reads them.
- **The face's routes,** beside the manifest and the bundle's files, are the control socket's reads and its cancel
  of a call, answered by the same code, so the screen never shows the host other than the control socket does; an
  account's and an organisation unit's removal, each read before it is done, stand on this face alone.
- **bmo-chat's `bmo-console-face` keeps the contract for it:** the manifest from the host's declaration and the
  bundle folder, the files, and the screens' guard over the reads. The host adds its own guard of the reads, the
  console token or a unit's key (`docs/api.md`, 「The console face」).

#### How the screen reads

- **It stands under the console's title bar where the console offers one** (bmo-web's `docs/web.md`, 「The title
  bar」): its route asks for the console's bar in its meta, and where the console provides the offer the screen draws
  no bar of its own; read where nothing offers it, it draws its own. Either bar holds the screen's name and mark
  alone.
- **Under the bar stands the screen's own row, its toolbar, and it is the only row there.** At its left end stands
  the way back where the catalogue shows one of its columns in another's place, then the view switch and the
  search, and at its right end the button that reads the view again, spinning until the view's lists are read,
  which stays in the row at a phone's width, the search giving up its width first.
  - The view switch is one dropdown, bmo-ui's one select at its small size (bmo-ui's `docs/components.md`,
    「Choosing a value」), that names the view standing by its icon and its word and lists the four: the
    catalogue, the schedules, the sessions and the external servers. It is as wide as the standing view's name at
    every width, so the row stays one line at a phone's width as well.
  - Every button in it is the layer's small button at its own size, centred in the row, its hover and press
    filling its own rounded shape alone; the way back and the reread are small square icon buttons, each named by
    its tooltip.
  - The way back leads to the tool list where the open tool stands in the tool list's place, and to the namespaces
    where the tool list stands alone; where every column the catalogue holds stands, there is none.
- **The catalogue's columns follow the room the screen has,** measured on the box under the toolbar and never on
  the window:
  - wide, the namespaces, the namespace's tools and the open tool stand side by side, the tools keeping a width
    a line of their description reads at, and the open tool carries a button that closes it;
  - narrower, the open tool stands in the place of the tool list beside the namespaces;
  - at a phone's width, each of the three stands alone in turn.
- **No value is shown as JSON.** A value stands as what it is: a list as its rows, an object as its named fields,
  a moment as a moment, a yes or a no as a state word.
  - A tool's hints read as state words: whether calling it twice does the same as once — yes, no or not
    known — and whether it reaches outside the host.
  - A tool's input and output schemas stand as their fields, one row each, nested fields under their parent's
    name: its name, its type, whether it is required, what it is for and what it takes (its choices, its range,
    its default). A schema of no fields stands as a highlighted code block.
  - A session's labels stand one row each, the label's name beside its value; a schedule's arguments stand as
    their named fields.

### Schedules

- **A tool declares when its entry is called,** in the entry's `[[entry.schedule]]` tables, each a cron pattern and
  the arguments the call is handed (`docs/api.md`, 「Schedules」). The host names no schedule of its own and knows no
  tool that has one: it reads every placed manifest's schedules as it reads the catalogue.
- **The host keeps every schedule of the catalogue as it stands.** A beat each second — or what `--schedule-every-ms`
  names — reads the catalogue's schedules; a schedule newly seen, or whose pattern or arguments changed, is next due
  at its pattern's first time after that beat, and one whose entry has left the catalogue is dropped.
- **A schedule due is called once,** at the first beat at or past its time, and is then due at its pattern's next
  time after that beat. So a beat that comes late calls it once, never once per time it passed, and a time that
  passed while the host was not running or stopping is not made up.
- **One call of a schedule runs at a time:** a time that comes while its last call still runs is passed over,
  one still running in a stopped host too.
- **A scheduled call is dispatched as `POST /tool-calls` dispatches one,** through the schema, capability and grant
  checks, under a record of its own made for that call: `holderName` `schedule`, the entry's namespace, its
  capabilities and its grant, and the host's variables `--pass-env` names. What that record's tools kept ends as
  the call answers.
- **What a schedule stands at is kept in the host's process alone:** when it is next due, when its last call was
  made, why that call failed where it did, and whether one runs. `GET /schedules` answers it; a failure is said in
  the host's log as well. A restart begins every schedule afresh.

## What a namespace says of itself

- **Beside its tools, a namespace may say three things,** each declared in its entries' manifests:
  - **a listing:** the line each entry declares about what it serves and its order, carried as each tool member's
    `listing`, which a caller may write into its own instructions in that order;
  - **its facts,** in the namespace member's `facts`, as JSON — what a reader needs beyond the tools: the verb a
    sending entry needs, the record a recording entry leaves, the icon each declares, and each list its entries add
    an item to;
  - **its resources,** listed and read on the namespace's own path for the sessions holding what they ask.
- **Each entry adds to them from its manifest:** its listing line, in its order; its verb, record and icon to the
  facts' verbs, records and icons; each item of its `lists`, headed with the entry's name, to the list it names;
  its tool's resources (「Placed tools」).
  - The host names no list: which lists a namespace's facts carry is its entries', and a list is started by the
    first entry naming it.
- **The host adds the digest of what the namespace shows** to its facts: the SHA-256 of every entry the token sees
  in it, ordered by name, each with its name, description, input and output schemas and its read-only, destructive
  and open-world hints. So an entry added or a schema changed moves it, and a reader whose cached prompt carries it
  starts its next session afresh.
- **A namespace holding any entry the token sees always has facts,** its digest among them.

## What a record's tools keep

- **What a record's calls share is kept by the shared helpers,** one process of each per record, started at the
  first call of a tool naming it and held beside the record in the host's process (「Shared helpers」); nothing
  kept is ever written down.
- **A placed tool's server and a shared helper are kept the same way,** one of each per record.
- **What a record keeps is ended with the record** — a server, a shared helper and whatever each holds — where no
  newer one took its place before (「Shared helpers」, 「A call」), at the first of:
  - the record being revoked;
  - the record's `expiresAt` passing, which the host's sweep looks for, dropping the record;
  - the host's stop, once its last call has ended (「The host's stop」), and the parent-death signal where the host
    itself is gone, every process it started ending with it.

## Grants

- **A tool that acts on something a session may or may not touch declares the resource in its entry's `grant`:**
  an opaque string the issuer and the tool agree on, which the host compares and never reads. A tool that only
  reads declares none, and a bundle's form of a tool acts under none.
- **A call of an entry declaring a grant runs only where the record's `grants` hold that resource,** compared whole.
  Otherwise it is refused before anything runs, the missing resource named: 403 `forbidden` on the control socket,
  a failed tool result on the tools face and the call-back socket.
- **A claim is checked the same way:** an entry claiming an address is answered as the claimant only where the
  record's grants hold its grant (`docs/api.md`, 「Claims」).
- **The issuer decides what a session may act on** by the grants it writes into the record; the host refuses what
  the record does not hold and asks nobody else.

## The harness plugin

- **`bmo-pocket mcp` is the host's MCP server for a harness that starts its servers itself,** on standard input
  and output, holding one tool session's token (`docs/api.md`, 「The harness plugin」). It is a client of the
  control socket and nothing more: every tool it serves is one call of one route through `bmo-pocket-client`.
- **It serves `pocket_namespaces`, `pocket_tools`, `pocket_tool` and `pocket_call`,** and beside them every hosted
  tool of the session's namespaces under the name `<namespace>_<name>`, read afresh at each `tools/list`. A tool
  placed or taken away is in or out of its next list.
- **The `bmo-pocket` skill** tells a harness what the plugin is for, how to start it with a token, which tool reads
  what, how a refusal reads, and where making a tool is said (`docs/authoring.md`), with the verbs that put, list
  and take one.
