# Contributing

Thank you for helping to make SIPHON better.

## Problems and ideas

[Open an issue](https://github.com/SECURITY-BUFFOR/SIPHON/issues/new/choose). Search the existing ones first, also the closed ones.

- **Never put names, emails or passwords of real people into an issue**, a test or a screenshot. Use invented ones.
- Vulnerabilities do not belong into issues: [SECURITY.md](SECURITY.md) says how to report them.

## Changes to the code

Small fixes are welcome as a pull request right away. For anything larger, open an issue first, so that we agree on the way
before you spend time on it.

You need stable Rust, 1.89 or newer, Node.js 22 and Docker. [Development](https://siphon.securitybuffor.com/docs/development/) says how to run SIPHON on
your own machine and where everything is.

A pull request

- is about one thing and says what changes for the people who use SIPHON;
- comes with a test that fails without the change;
- passes the checks that also run on GitHub:

  ```sh
  scripts/test.sh                                              # formatting, clippy and all Rust tests
  (cd web && npm ci && npm run typecheck && npm run build)     # the web app
  ```

  For changes to the web app also run `scripts/e2e.sh`, for changes in `deploy` `scripts/install-test.sh`;
- adds a line under `Unreleased` in [CHANGELOG.md](CHANGELOG.md) if users or administrators notice the change;
- changes the database only with a new file in `migrations`. Existing ones stay as they are, because servers have run them.

SIPHON is for authorized tests. We do not take changes that help to hide a campaign from the client who ordered it, to send without
the checks of the engagement, or to make agents stay on a machine after they were removed.

The documentation is in [SIPHON-website](https://github.com/SECURITY-BUFFOR/SIPHON-website), in `content/docs`.

## Licence

SIPHON is under the [GNU Affero General Public License v3.0 or later](LICENSE). By contributing you agree that your contribution
is, too.
