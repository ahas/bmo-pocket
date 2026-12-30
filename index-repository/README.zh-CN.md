[English](README.md) | [한국어](README.ko.md) | [日本語](README.ja.md) | **简体中文**

# BMO 插件列表

公开的 BMO 插件列表。GitHub Actions 每 6 小时读取带有主题 `bmo-plugin` 的公开仓库，并将 `index.json` 发布到
GitHub Pages。每个 BMO 获取该文件后在本地搜索。

## 发布插件

1. 创建一个只放一个插件的公开仓库：在根目录放置 `SKILL.md`、`tool.toml`、`mcp.toml`、`persona.md`、`prompt.md` 或
   `voice.toml`，或者用 `bmo-extension.toml` 组织多个项目。
2. 需要时在 `bmo-extension.toml` 中填写类别和开发者；成人内容请加上 `adult = true`。
   PNG、JPG、SVG 图标和介绍图片用 `icon` 和 `pictures` 指定。
3. 给仓库添加主题 `bmo-plugin`。
4. 大约 6 小时内会出现在列表中。热门程度按星标数计算。

详细步骤和限制见 [publishing](https://github.com/ahas/bmo-pocket/blob/main/docs/publishing.md)。仓库被拒绝的原因记录在
[`listed.json`](listed.json) 中。

## 下架插件

移除主题、将仓库设为私有或删除仓库。下一次运行时它会从列表中消失。

## 举报

发现有害或违反规则的插件，请[提交举报](../../issues/new?template=report.yml)。

## 屏蔽

在 `index.toml` 中添加条目。该仓库或所有者将从列表中移除，读取此列表的实例也会拒绝安装。

```toml
[[blocked]]
repository = "<owner>/<name>"   # 或: owner = "<owner>"
reason = "malicious"            # 或: "rules"
```

## 创建自己的列表

1. 将此文件夹的内容复制到你自己的公开仓库。
2. 设置 `index.toml` 中的 `title` 和 `topic`。
3. 在 Settings 中将 Pages 的来源设为 GitHub Actions。
4. 运行一次 `index` 工作流。不需要任何密钥。
5. 在 BMO 中，由管理员将该仓库地址添加到平台的插件列表。
