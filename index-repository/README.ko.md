[English](README.md) | **한국어** | [日本語](README.ja.md) | [简体中文](README.zh-CN.md)

# BMO 플러그인 목록

공개 BMO 플러그인 목록입니다. 6시간마다 GitHub Actions가 토픽 `bmo-plugin`이 붙은 공개 저장소를 읽어 `index.json`을
GitHub Pages에 올립니다. 각 BMO는 그 파일을 받아 자기 안에서 검색합니다.

## 플러그인 올리기

1. 플러그인 하나를 담은 공개 저장소를 만듭니다. 루트에 `SKILL.md`, `tool.toml`, `mcp.toml`, `persona.md`,
   `prompt.md`, `voice.toml` 중 하나를 두거나, 여러 항목을 `bmo-extension.toml`로 묶습니다.
2. 필요하면 `bmo-extension.toml`에 카테고리와 개발자를 적고, 성인물이면 `adult = true`를 적습니다.
   PNG, JPG, SVG 아이콘과 소개 이미지는 `icon`과 `pictures`에 적습니다.
3. 저장소에 토픽 `bmo-plugin`을 붙입니다.
4. 6시간 안팎이면 목록에 나옵니다. 인기순은 별 수를 따릅니다.

자세한 방법과 제한은 [publishing](https://github.com/ahas/bmo-pocket/blob/main/docs/publishing.md)에 있습니다. 저장소가
거절된 이유는 [`listed.json`](listed.json)에 남습니다.

## 플러그인 내리기

토픽을 떼거나, 저장소를 비공개로 바꾸거나 지웁니다. 다음 실행에서 목록에서 빠집니다.

## 신고

해를 끼치거나 규칙을 어기는 플러그인은 [신고](../../issues/new?template=report.yml)해 주세요.

## 막기

`index.toml`에 항목을 더합니다. 그 저장소나 소유자는 목록에서 빠지고, 이 목록을 보는 곳에서는 설치도 거절됩니다.

```toml
[[blocked]]
repository = "<owner>/<name>"   # 또는: owner = "<owner>"
reason = "malicious"            # 또는: "rules"
```

## 내 목록 만들기

1. 이 폴더의 내용을 자기 공개 저장소에 복사합니다.
2. `index.toml`의 `title`과 `topic`을 정합니다.
3. Settings에서 Pages의 출처를 GitHub Actions로 둡니다.
4. `index` 워크플로를 한 번 실행합니다. 비밀 값은 필요 없습니다.
5. BMO에서 관리자가 그 저장소 주소를 플랫폼의 플러그인 목록에 더합니다.
