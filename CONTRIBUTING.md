# Contributing

Use this repository for listener and operator documentation. The Rust implementation lives in the [community-radio branch](https://codeberg.org/shayan13g/darkfi/src/branch/community-radio) of a DarkFi fork. Follow the [DarkFi developer notes](https://dark.fi/book/dev/dev.html) for code contributions.

Keep station and app changes reviewable separately. Mention the module in each commit subject. Record the revision, enabled features, exact commands, test results and skipped checks. Redact logs before sharing.

When advancing the source revision, update the darkfi submodule, README, direct checkout command, pinned links and changelog together. Verify a new clone can fetch that revision. Keep local builds and operator data out of commits.
