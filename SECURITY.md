# Reporting problems

## Tidy removed something it shouldn't have

This is the most serious kind of bug. [Open an issue](https://github.com/scttech/system_cleaner/issues/new/choose) and choose **Unwanted deletion**.

Before you do:

1. Don't empty your Trash or Recycle Bin.
2. Find the matching lines in the audit log (`audit.jsonl` in Tidy's data folder; see the [FAQ](docs/FAQ.md#where-does-tidy-keep-its-own-files)).
3. Remove anything private from them. Issues are public, and file paths can contain your name or project names.

## Security vulnerabilities

Please don't open a public issue. Use **Report a vulnerability** on the repository's [Security tab](https://github.com/scttech/system_cleaner/security).

Examples: making Tidy delete something outside its allowed folders, through a crafted plan file, symlink or junction; or getting it to act with more rights than the person running it.

## Supported versions

Only the latest release gets fixes.
