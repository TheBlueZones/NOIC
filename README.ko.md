# NOIC

[English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Français](README.fr.md) ·
[日本語](README.ja.md) · [한국어](README.ko.md)

터미널에서 시작한 작업을 데스크톱에서 같은 대화로 이어갈 수 있습니다.
테스트가 통과한 뒤 파일이 바뀌면 테스트를 시작했을 때와 현재의 차이를 확인할 수 있습니다.

## 계정 없이 체험하기

macOS 또는 Linux에 [uv](https://docs.astral.sh/uv/), Git, Bash가 필요합니다.
처음 실행할 때 Python과 의존 패키지를 내려받습니다. 데모는 미리 준비한 응답을 사용하고 로컬에서만 통신합니다.

```sh
git clone --branch noic-v0.3.0 --depth 1 https://github.com/TheBlueZones/NOIC.git
cd NOIC
uv run --locked --python 3.12 python scripts/try_noic.py
```

100위안 이상 주문은 배송비가 무료여야 하지만 정확히 100위안인 경우 테스트가 실패합니다.
조건을 수정하면 세 테스트가 모두 통과합니다. 이후 배송비가 변경되면 99위안 테스트가 실패합니다.
예상한 대로 진행되면 마지막 줄이 `PASS`로 시작합니다. 종료할 때 임시 파일을 삭제합니다.

## 내 프로젝트에 적용하기

**명령은 사용자 권한으로 실행되며 명령마다 승인을 요청하지 않습니다.**
요청은 선택한 모델 제공업체로 전송됩니다. [보안 안내](docs/security.md)를 확인하고
신뢰할 수 없는 프로젝트는 가상 머신이나 컨테이너에서 실행하세요.

```sh
uv tool install --python 3.12 .
noic login
cd /path/to/your/project
noic --live
```

첫 메시지를 보낸 후 앱이나 `noic web`에서 같은 대화를 여세요. 접속 URL은 공유하지 마세요.
[네이티브 앱](native/README.md)은 중국어로 표시됩니다. Apple Silicon 버전은 macOS 13 이상이 필요합니다.
각 릴리스 초안에서 서명 유형과 Apple 공증 여부를 확인할 수 있습니다. [배포 안내](native/NOTICE.md)를 참고하세요.

NOIC는 [Microsoft FreeHand][upstream]에서 독립적으로 개발하는 포크입니다. 데이터는 `~/.noic`에 저장됩니다.
[MIT 라이선스](LICENSE) · [사용 안내](docs/usage.md)

[upstream]: https://github.com/microsoft/FreeHand/blob/a5e3ebefb17393649549ff855551e4fd74bccadc/README.ko.md
