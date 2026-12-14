# Changelog

MergeTray is in early development and publishes signed Apple Silicon macOS
development builds as GitHub Releases on `mergetray/mergetray` and on
[mergetray.com/updates](https://mergetray.com/updates/).

Each published update builds its release notes from the commits merged to `main`
since the previous published build (see `scripts/build-website.mjs` and
`scripts/publish-update.mjs`) and surfaces them on GitHub Releases, the
updates page, and inside the app's update dialog via
[`latest.json`](https://mergetray.com/updates/latest.json). GitHub draft
releases also collect merged pull request titles via Release Drafter
(`.github/release-drafter.yml`).
