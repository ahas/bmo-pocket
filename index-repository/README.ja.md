[English](README.md) | [한국어](README.ko.md) | **日本語** | [简体中文](README.zh-CN.md)

# BMO プラグイン一覧

公開されている BMO プラグインの一覧です。6 時間ごとに GitHub Actions がトピック `bmo-plugin` の付いた公開リポジトリを
読み取り、`index.json` を GitHub Pages に公開します。各 BMO はそのファイルを取得し、手元で検索します。

## プラグインを公開する

1. プラグインを 1 つ入れた公開リポジトリを作ります。ルートに `SKILL.md`、`tool.toml`、`mcp.toml`、`persona.md`、
   `prompt.md`、`voice.toml` のいずれかを置くか、複数の項目を `bmo-extension.toml` でまとめます。
2. 必要に応じて `bmo-extension.toml` にカテゴリと開発者を書きます。成人向けなら `adult = true` も書きます。
   PNG、JPG、SVG のアイコンと紹介画像は `icon` と `pictures` に指定します。
3. リポジトリにトピック `bmo-plugin` を付けます。
4. 6 時間ほどで一覧に表示されます。人気順はスターの数で決まります。

詳しい手順と制限は [publishing](https://github.com/ahas/bmo-pocket/blob/main/docs/publishing.md) にあります。
リポジトリが拒否された理由は [`listed.json`](listed.json) に残ります。

## プラグインを取り下げる

トピックを外すか、リポジトリを非公開にするか削除します。次の実行で一覧から外れます。

## 通報

害のあるプラグインやルールに反するプラグインは[通報](../../issues/new?template=report.yml)してください。

## ブロック

`index.toml` に項目を追加します。そのリポジトリや所有者は一覧から外れ、この一覧を参照する環境ではインストールも
拒否されます。

```toml
[[blocked]]
repository = "<owner>/<name>"   # または: owner = "<owner>"
reason = "malicious"            # または: "rules"
```

## 自分の一覧を作る

1. このフォルダの中身を自分の公開リポジトリにコピーします。
2. `index.toml` の `title` と `topic` を設定します。
3. Settings で Pages のソースを GitHub Actions にします。
4. `index` ワークフローを一度実行します。シークレットは不要です。
5. BMO で管理者がそのリポジトリのアドレスをプラットフォームのプラグイン一覧に追加します。
