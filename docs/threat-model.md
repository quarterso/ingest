# Threat notes

These notes say what the ingest crates (`schema`, `readers`, `quarter-files`) protect, what they do not, and where a careful user can still go wrong. They describe the code at this commit. No independent security review has been done.

## 1. Masking

Masking is `schema::mask`. It hides two patterns in text. It is not a detector of personal data, and passing text through it does not make the text safe to publish.

Where these crates apply it:

- `quarter-ingest read --mask` and every MCP read run `schema::mask`, then one more step that masks email addresses (below).
- Nothing else is masked for you. A record id and a file path pass through as given.

Rule 1, long digit runs:

- Every run of six or more numeric characters, with nothing between them, becomes `****` followed by the last four characters of the run.
- A numeric character is any character Unicode classes as a number: ASCII digits, digits of other scripts, and also fractions, superscripts and Roman numeral characters.
- A run of five or fewer is left as it is.

Rule 2, card numbers written in groups. A stretch of text is masked as one card number, to `****` and its last four digits, only when all of this holds:

- It uses the ASCII digits `0` to `9`.
- It starts where the character before is not a digit, and it is not inside a word: no ASCII letter or underscore comes before it without a space or other punctuation in between. Hyphens and digits do not end a word.
- The first group has exactly four digits. It starts with 3, 4, 5 or 6, or lies between 2221 and 2720.
- The groups are joined by one ASCII space each, or by one ASCII hyphen each. It is the same character throughout.
- Each later group has 1 to 6 digits. Every group but the first and last has at least 3. The last has at least 2.
- There are 12 to 19 digits in all, and they pass the Luhn check.
- No group is followed directly by an ASCII letter or an underscore, and a number joined by hyphens is not followed by a hyphen and then a letter or an underscore.
- A group that is followed directly by another ASCII punctuation mark and then a digit, such as an expiry `12/28`, an amount `49.99` or a date, is not counted as part of the card.

When several lengths fit, the longest one that passes is taken.

What is joined and what is not:

| Between the groups | Joined as one card |
|---|---|
| One ASCII space (U+0020) | Yes |
| One ASCII hyphen (U+002D) | Yes |
| Two or more spaces or hyphens | No |
| A mix of spaces and hyphens in one number | No |
| A dot, a slash, a comma, an underscore | No |
| A tab or a line break | No |
| A no-break space (U+00A0) or any other Unicode space | No |
| An en dash (U+2013) or any other Unicode dash | No |

When the groups are not joined, each group is a short run and stays visible. A 16-digit card written `4111.1111.1111.1111` is shown in full.

Other stated limits, each checked by a doctest in `crates/schema/README.md`:

- A grouped number that fails the Luhn check is shown in full. One mistyped digit is enough.
- A grouped card whose first group is not four digits, or that starts with 0, 1, 7, 8 or 9, is shown in full.
- A grouped card that touches a letter or an underscore on either side, such as `card4111 1111 1111 1111`, is shown in full.
- A grouped card whose last group is followed directly by a punctuation mark and a digit is shown in full, because of the last rule above: that group is left out and the rest fails the checks. An unquoted spreadsheet row such as `4111 1111 1111 1111,49.99` is the common case. With a space after the comma, or with the card in quotes, it is masked.
- Account numbers, IBANs, sort codes, phone numbers and tax ids written in groups of five digits or fewer are shown in full.
- The last four digits always stay. With the text around them they may still identify an account.
- Names, addresses, email addresses, and ids that mix letters and digits are never touched.
- Masking a second time can change the text again. If the four digits kept from a card and the groups after it together form another card number, the second pass masks that too. `5555 5555 5555 4444 3333 2222 1111` becomes `****4444 3333 2222 1111` and then `********1111`.

What is tested: on 20,000 random strings, no run of six or more numeric characters is left after `mask`. See `masking_holds_on_random_strings` in `crates/schema/src/gate.rs`.

A separate point about records: a record carries a counterparty name, an email address and a memo only as SHA-256 hashes. The hashes have no salt. Anyone with a list of likely names or addresses can hash the list and match it. Treat those hashes as identifiers that can be reversed by guessing.

Email masking, on the display path only:

- The `read --mask` output and every MCP read run one more step after `schema::mask`: email addresses in the text shown are masked. A local part of `[A-Za-z0-9._%+-]+`, an `@`, and a domain of dot-separated `[A-Za-z0-9-]+` labels become the local part's first character, `***`, the `@` and the domain kept: `jane.doe@example.com` is shown as `j***@example.com`. A domain needs a dot between two non-empty labels and a last label of at least two ASCII letters, so `10@12.50` (a quantity at a price) and `jane@example.` (a trailing dot) are left alone, while a sentence period after a real domain is kept as text: `jane@example.com.` is shown as `j***@example.com.`. A second pass changes nothing. `@handle`, `a@b` with no dot, amounts and dates are left alone.
- This step is for display only. It does not touch `schema::mask` or the bytes a record is built from, where an email passes through as before (see `crates/schema/README.md`). To summarise what is shown through `read --mask` and MCP: long digit runs, card numbers and email addresses are masked; names are not.
- Names are never masked, anywhere. An MCP client may send a tool's output to its model provider; the names in the file pass through to the provider (emails are masked). Do not share a folder whose files hold names you cannot send there.
- A non-ASCII local part is not masked. The local part is matched as `[A-Za-z0-9._%+-]+`, so an address such as `josé@example.com` is left alone and passes through to an MCP client's model provider. Mask or remove such text yourself before sharing.

## 2. The fingerprint key

Bank account numbers in a bank file (BAI2, camt.053, OFX, NACHA) become fingerprints, and a bank file's record ids carry them. The fingerprints are made with a key, so nobody without it can link them to an account or work a number back out.

- The key lives in `$XDG_CONFIG_HOME/quarter/ingest.key`, or `~/.config/quarter/ingest.key`, made the first time `quarter-ingest` reads a bank file: 32 random bytes, in a folder and a file only you can read.
- A key file that your group or others can read is refused, and so is one inside a git work tree unless an ignore rule covers it.
- The key sits in the file and in process memory unencrypted. Anyone who can read the file as its owner, or as root, can make the same fingerprints.
- **Losing or replacing the key changes every bank-file id from then on.** Outputs made before stay valid; they just no longer match ids made after. Back the key up with your other private keys.
- `--ephemeral-key` makes a fresh key for one run and keeps nothing on disk. Ids then match within that run only.
- Reading a CSV, a processor export or a books report needs no key, and makes no file.

## 3. Canonical record bytes: where it goes wrong

A record's canonical bytes are canonical JSON (the `quarter-files-read/1` contract). Two programs agree only if they write the same bytes.

- **A `serde_json` feature can change the bytes.** The Rust code relies on `serde_json` keeping object keys sorted. If any crate in your build turns on the `preserve_order` feature of `serde_json`, keys come out in insertion order; the `arbitrary_precision` feature breaks the number rules in a similar way. Cargo turns a feature on for the whole build when any dependency asks for it. Check with `cargo tree -e features -i serde_json`.
- **Numbers.** Only integers from -(2^53 - 1) to 2^53 - 1 are allowed. Fractions, exponents and minus zero are refused, because programs write them differently. Money is in minor units. JavaScript reads larger integers inexactly, which is why they are refused.
- **Text is not normalised.** `é` as one code point and as `e` plus a combining accent are different bytes and different hashes. Upper and lower case differ. Normalise before you build the record if your sources disagree.
- **Keys must be ASCII.** JCS sorts keys by UTF-16 code units and this code sorts by bytes. The two orders are the same for ASCII, and other keys are refused.
- **One spelling for a time.** `YYYY-MM-DDTHH:MM:SS.ffffffZ`, always UTC, always six fraction digits. `2026-11-25T12:00:00Z` is refused.
- **Hex is lower case.** An upper-case hash is refused.
- **Absent, not null.** An optional field with no value is left out, and `null` is refused.
- **Depth.** The Rust JSON reader refuses more than 127 arrays or objects inside one another.

## 4. Not covered at all

- Availability. A hostile input can make a reader refuse. Sizes are capped so that it does not read without limit.
- Windows. The crates do not build there.
