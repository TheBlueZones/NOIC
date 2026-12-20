# NOIC

[English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Français](README.fr.md) ·
[日本語](README.ja.md) · [한국어](README.ko.md)

ターミナルで始めた作業を、デスクトップで同じ会話のまま続けられます。
テストに合格した後で別の作業が入っても、テスト開始時と現在のファイルの差分を確認できます。

## アカウントなしで試す

macOS または Linux で [uv](https://docs.astral.sh/uv/)、Git、Bash を用意してください。
初回は Python と依存パッケージをダウンロードします。デモは定義済みの応答を使い、通信はローカルで完結します。

```sh
git clone --branch noic-v0.3.0 --depth 1 https://github.com/TheBlueZones/NOIC.git
cd NOIC
uv run --locked --python 3.12 python scripts/try_noic.py
```

100 元以上の注文は送料無料のはずですが、ちょうど 100 元の注文でテストが失敗します。
条件を修正すると 3 件とも合格します。その後、送料が変わり、99 元のテストが失敗します。
この流れを確認できると最終行に `PASS` と表示されます。終了時に一時ファイルを削除します。

## 自分のプロジェクトで使う

**コマンドは利用者の権限で実行され、コマンドごとの承認は求められません。**
リクエストは選択したモデルの提供元に送られます。[セキュリティガイド](docs/security.md)を確認し、
信頼できないプロジェクトには仮想マシンかコンテナを使ってください。

```sh
uv tool install --python 3.12 .
noic login
cd /path/to/your/project
noic --live
```

最初のメッセージを送ったら、アプリまたは `noic web` で同じ会話を開けます。URL は共有しないでください。
[ネイティブアプリ](native/README.md)の表示言語は中国語です。Apple シリコン搭載 Mac では macOS 13 以降が必要です。
署名の種類と Apple の公証状況は各リリースの下書きに記載されています。
[配布に関する注意事項](native/NOTICE.md)もご確認ください。

NOIC は [Microsoft FreeHand][upstream] から派生した独立プロジェクトです。データは `~/.noic` に保存します。
[MIT ライセンス](LICENSE) · [使い方](docs/usage.md)

[upstream]: https://github.com/microsoft/FreeHand/blob/a5e3ebefb17393649549ff855551e4fd74bccadc/README.ja.md
