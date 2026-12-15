# Security

**English** | [Deutsch](SECURITY_de.md)

## Supported versions

Security fixes are provided for the latest version. The plugin manager of
KiCad offers it by itself.

## Reporting a vulnerability

Please do not report security vulnerabilities as a public issue. Use the
private reporting of GitHub: in the repository under **Security**, the button
[**Report a vulnerability**](https://github.com/the78mole/DiggerRouter/security/advisories/new).

Helpful are the version of DiggerRouter and KiCad, the operating system and a
description of how the problem can be triggered, ideally with an example
board.

DiggerRouter is a spare-time project. You will get an answer as quickly as
possible, there is no fixed deadline.

## What is in scope

DiggerRouter runs locally next to KiCad and opens no network connections.
Relevant above all are:

- a crafted board or request that makes the routing core `digger-core` or
  the plugin do more than crash, for example execute foreign code or write
  outside the board,
- problems in the package for the plugin manager or in its publication (PCM
  repository, releases, workflow).

Bugs in KiCad itself or in `kicad-python` belong to the respective projects.
