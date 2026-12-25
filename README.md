# fixerupper-cli

Reviewable command-line migrations for 4D project sources. It adapts the
[fixerupper](https://github.com/miyako/fixerupper) macros to address converted
project warnings, errors and compatibility problems. These fixes are **not
proofs of behavioral equivalence**.

## Install

When a release is published, download the archive for your platform and its
`SHA256SUMS` from the [latest release](https://github.com/miyako/fixerupper-cli/releases/latest).
Verify the archive before extracting; for example on macOS:

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing
unzip fixerupper-vVERSION-universal-apple-darwin.zip
./bin/fixerupper --version
```

Match the filename in `SHA256SUMS` to the archive and require a successful
verification. On Linux use `sha256sum -c --ignore-missing SHA256SUMS`; on
Windows compare `Get-FileHash <archive> -Algorithm SHA256` with the matching
line in `SHA256SUMS`. Archives contain the standalone executable under `bin/`
and do not require a separate Python installation. The published asset names
are `fixerupper-vVERSION-universal-apple-darwin.zip`,
`fixerupper-vVERSION-x86_64-pc-windows-msvc.zip`, and
`fixerupper-vVERSION-x86_64-unknown-linux-gnu.zip`. Replace `VERSION` with the release
version. No release is implied by the presence of this workflow.

## Plan, review, apply

Back up the original project and conversion logs. Work only on an isolated
copy, closed in 4D. Write the plan outside the sources directory:

```sh
fixerupper enable-button --root "$COPY/Project/Sources" > button-plan.json
fixerupper scrollable-area --root "$COPY/Project/Sources" --log conversion-log.json > area-plan.json
```

The optional JSON `--log` correlates scrollable-area diagnostics with form
groups; planning never writes sources. Each JSON plan has `version`, resolved
`root`, `candidates`, and `skipped`, plus warnings and, for scrollable areas,
`formsScanned` and `diagnostics`. Each candidate starts with `"approved": false`
and carries a source hash and proposed change. Inspect every candidate, skipped
item and diagnostic, and change `"approved"` to `true` only for reviewed cases
in a separate plan copy. Then run the corresponding command:

```sh
fixerupper enable-button --root "$COPY/Project/Sources" --apply-reviewed reviewed-button.json --confirm-isolated-copy
fixerupper scrollable-area --root "$COPY/Project/Sources" --apply-reviewed reviewed-area.json --confirm-isolated-copy
```

Apply rescans sources and rejects altered, duplicate, or stale approved
candidates. It stages files before replacement; replacement of multiple files
is **not transactional** if an operating-system error occurs. The confirmation
is the operator's assertion, not a check that a copy is isolated or closed.
Apply prints JSON with `applied`, `files` and `unapproved`; zero approvals makes
no edits. Errors go to stderr with nonzero exit status. Preserve backups,
inspect the resulting diff, compile, and test affected forms in 4D.

The other commands plan by default and apply all supported deterministic
candidates with explicit confirmation; inspect `candidates`, `skipped`, and
warnings first:

```sh
fixerupper mandatory --root "$COPY/Project/Sources"
fixerupper mandatory --root "$COPY/Project/Sources" --apply --confirm-isolated-copy
fixerupper radio-group --root "$COPY/Project/Sources" --apply --confirm-isolated-copy
fixerupper dark-mode --root "$COPY/Project/Sources" --apply --confirm-isolated-copy
fixerupper highlight-button --root "$COPY/Project/Sources" --log conversion-log.json --apply --confirm-isolated-copy
```

`mandatory` implements the standard fixerupper catalog fix: for each
`field_extra` marked `mandatory="true"`, set the containing field's
`not_null="true"` and `never_null="false"`. Unknown mandatory values are
reported and left unchanged. Review the data and constraints, restart 4D, and
verify application behavior; changing the catalog does not prove existing
data satisfies the constraint.

`radio-group` follows the macro's same-first-character heuristic for the
`dataSource` of radio buttons on a page. A shared first character does **not**
prove that buttons belong together; inspect the plan and test every group.
Mixed, missing or nonalphabetic prefixes and conflicting existing groups are
skipped. `dark-mode` applies the macro's black/white object rules and adds
managed `normal` stylesheet rules. It reports removed stroke and fill values
and refuses conflicting existing `.normal` rules. Test both appearances.

`highlight-button` matches the two exact unsupported-highlight/background-offset
conversion messages to uniquely identified project or table form buttons.
It preserves existing classes, reports removed properties, and installs the
MIT-licensed SVG and managed CSS when needed. It requires the standard
`Project/Sources` layout, refuses conflicting assets or styles, and reports
missing or ambiguous form objects. The command can repair missing managed
support files for previously converted buttons; inspect `supportFiles`.

The color migration requires the local `colors.json` from an installed 4D SVG
component, with a 256-entry `indexed` array. The CLI does not redistribute
that palette: its upstream license prohibits distributing true copies. Confirm
that the supplied palette matches the project's original 4D palette:

```sh
fixerupper object-set-color --root "$COPY/Project/Sources" --palette "$PALETTE" > color-plan.json
fixerupper object-set-color --root "$COPY/Project/Sources" --palette "$PALETTE" --apply-reviewed reviewed-color.json --confirm-isolated-copy
```

Color plans use the same individually approved, hash-checked workflow as
button plans, including a palette hash. Only simple variable or literal object
targets and constant integer expressions with `+`, `-`, `*`, parentheses and
documented color constants are translated. Dynamic expressions, localized
commands bearing `:C271`, and an alternate foreground that
`OBJECT SET RGB COLORS` cannot represent are reported as skipped. Other
localized spellings may not be detected. Inspect the results and test the
original object states and alternating rows in 4D.

The button migration only recognizes English command names with an `_O_`
prefix or a matching `:C192`/`:C193` command ID, and simple variable targets
or `*; "literal"`. Bare unnumbered spellings are skipped because they may
resolve to project methods; unsupported syntax, mismatched IDs and recognized
localized command IDs are also reported as skipped. Other localized spellings
may not be detected. The obsolete commands can affect all instances of a
variable, while `OBJECT SET ENABLED` acts on the current form: review callers
and simultaneous windows, and do not approve cases requiring wider scope.

The scrollable-area migration scans `Forms` and `TableForms` for editor groups
of at least two unambiguous single-column list boxes on one page. It replaces
object identities, may discard properties (reported as `discardedProperties`),
and can change layout, styles, selection, resizing and events. It does not
rewrite references or prove that dynamic references do not exist. Unsupported
or ambiguous groups are skipped. The macro's 4D `Bool` behavior is preserved:
true booleans and nonzero numeric vertical-scrollbar values give column width
zero; strings `hidden`, `visible`, and `automatic` use the original width.
This does not prove equivalent layout.

## Development and attribution

Run `cargo test --locked --all-targets` and `cargo build --locked --release`.
The resulting `target/release/fixerupper` is a native Rust executable.
Release archives include dependency license notices. The release workflow
requires macOS Developer ID and notarization credentials and the central
Windows signing policy; it fails rather than publishing unsigned substitutes.

The initial migration algorithms and tests originate in
[miyako/skills](https://github.com/miyako/skills) revision
`99319958aa60c9090c60eaf4e7bf4a3416fc2e01`, and adapt the MIT-licensed
[button](https://github.com/miyako/fixerupper/blob/main/FixerUpper/Project/Sources/Methods/macro_replace_enable_button.4dm)
and [scrollable-area](https://github.com/miyako/fixerupper/blob/main/FixerUpper/Project/Sources/Methods/scrollable_area_to_listbox.4dm)
macros. Additional macros, SVG and test fixtures come from
[miyako/fixerupper](https://github.com/miyako/fixerupper) revision
`ec3dcace0d391e1fcd5393cd9de23fe32540c66c`. See `LICENSE` and
`THIRD_PARTY_LICENSE`.
