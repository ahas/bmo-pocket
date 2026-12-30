# Publishing a plugin, and running a list

A public list is one file, `index.json`, that each installation reads and searches on its own. A GitHub repository
builds it by GitHub Actions from the repositories carrying its topic and publishes it on GitHub Pages, so no server
stands between a maker and a reader. The default list's repository is `https://github.com/ahas/bmo-plugins`, its
topic `bmo-plugin`.

## Publishing a plugin

1. Make a public GitHub repository holding the plugin. One repository is one plugin, in any shape a source bundle
   takes (`docs/catalogue.md`, 「Kinds」): one item at the root, by its kind file; several items in folders, filed by
   `bmo-extension.toml`; or a repository of skills written for another coding tool.
2. Add `bmo-extension.toml` to say how it is listed: its category, its developer, its texts in several languages,
   whether it is for adults and its pictures (`docs/catalogue.md`, 「The extension manifest」). One item at the root
   needs none unless it has something of these to say. For a skill named `notes`:

   ```toml
   name = "notes"
   category = "productivity"
   developer = "A maker"
   icon = "art/icon.png"
   pictures = ["art/first.png", "art/second.jpg"]

   [contributes]
   skills = ["SKILL.md"]
   ```

3. Add the list's topic to the repository, under the settings of its About box.
4. Wait for the next run of the list, at most about six hours, and look for the plugin in the marketplace.

A plugin is read from the head of the default branch, and a later push is read by a later run. An installation
installs the commit it showed, and tells its owner of a newer one.

- **For adults:** `adult = true` in `bmo-extension.toml`, or the topic `nsfw` on the repository. A marketplace hides
  such a plugin unless asked.
- **Taking it down:** remove the topic, make the repository private or delete it. The next run drops it. Copies
  already installed stay.
- **Limits:** at most 500 text files and 8 MiB together with the PNG and JPEG files, which hold at most 2 MiB each;
  every other file holds at most 512 KiB, and a larger one stands only where a `voice.toml` names it. Links,
  submodules and other binary files are left out. A name holds at most 100 characters, a title 200, a description
  1,024 and a developer 100.
- **Not listed:** `listed.json` in the list's repository holds why each refused repository was refused. A refused one
  is read again once pushed to, or after seven days.

## Pictures

`icon` in `bmo-extension.toml` names the plugin's icon and `pictures` its introduction pictures, shown in that
order: each the path of a PNG, JPG or SVG file of the repository. A side holds at most 4096 pixels.

| Picture | PNG, JPG | SVG |
|---|---|---|
| Icon | 512 KiB | 64 KiB |
| Introduction picture, at most 8 | 2 MiB each | 512 KiB each |

A picture that does not hold refuses the plugin, the reason starting with its code:

- `picture-unreadable`: the file is no PNG, JPG or SVG picture, or does not decode;
- `picture-too-large`: it holds more bytes or pixels than it may;
- `picture-too-many`: more than 8 introduction pictures;
- `picture-missing`: the named file is not there.

A plugin shared from the console gets its pictures in the share dialog. An app folder on a PC that holds a binary
file, a PNG or JPG among them, cannot be shared.

## Running a list

1. Make a public repository holding the content of this repository's `index-repository/` folder.
2. Edit `index.toml`: the list's title, its topic, the repositories and owners it blocks and the repositories it
   marks for adults.
3. In the repository's settings, set the source of GitHub Pages to GitHub Actions.
4. Run the `index` workflow once from the Actions tab. It runs again every six hours and when `index.toml` changes.
   No secret is needed.

The list is then at `https://<owner>.github.io/<name>/index.json`. An administrator of an installation adds the
repository's address among its plugin lists, or the address of an `index.json` served anywhere else over `https`.

- **Reports** arrive as issues of the list's repository, through its report form.
- **Blocking:** a `[[blocked]]` entry of `index.toml` leaves the repository or the owner out of the next list, and
  every installation reading the list refuses it.
- **Cost:** GitHub's free allowances for public repositories cover the runs and the pages. A run reads at most 500
  repositories that changed; the rest wait for the next. A search GitHub does not answer whole fails the run, which
  leaves the list as it was published.
- **The builder** is `bmo-pocket catalogue index`, built by the workflow from this repository and the base libraries
  it stands on.
