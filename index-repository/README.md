**English** | [한국어](README.ko.md) | [日本語](README.ja.md) | [简体中文](README.zh-CN.md)

# BMO plugin list

A public list of BMO plugins. Every six hours GitHub Actions reads the public repositories carrying the topic
`bmo-plugin` and publishes `index.json` on GitHub Pages. Each BMO reads that file and searches it itself.

## Publish a plugin

1. Make a public repository holding one plugin: `SKILL.md`, `tool.toml`, `mcp.toml`, `persona.md`, `prompt.md` or
   `voice.toml` at its root, or several items filed by `bmo-extension.toml`.
2. Optionally add `bmo-extension.toml` to set its category and developer, and `adult = true` where it is for adults.
   Its `icon` and `pictures` keys name a PNG, JPG or SVG icon and introduction pictures.
3. Add the topic `bmo-plugin` to the repository.
4. It appears within about six hours. Stars decide its popularity.

Details and limits: [publishing](https://github.com/ahas/bmo-pocket/blob/main/docs/publishing.md). Why a repository
was refused stands in [`listed.json`](listed.json).

## Take a plugin down

Remove the topic, make the repository private or delete it. The next run drops it.

## Report

[Open a report](../../issues/new?template=report.yml) for a plugin that does harm or breaks the rules.

## Block

Add an entry to `index.toml`. It leaves the repository or owner out, and installations reading this list refuse it.

```toml
[[blocked]]
repository = "<owner>/<name>"   # or: owner = "<owner>"
reason = "malicious"            # or: "rules"
```

## Run your own list

1. Copy this folder into a public repository of yours.
2. Set `title` and `topic` in `index.toml`.
3. In Settings, set the source of Pages to GitHub Actions.
4. Run the `index` workflow once. No secret is needed.
5. In BMO, an administrator adds the repository's address among the platform's plugin lists.
