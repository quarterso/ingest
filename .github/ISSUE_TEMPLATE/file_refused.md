---
name: My file is refused
about: A finance export that quarter-ingest will not read, or reads wrong
labels: format
---

Help us add or fix a reader. **Never paste a real account number, a real bank file or a customer name.** Redact every
digit that identifies an account before you attach anything.

**The vendor and the export.** Who made the file (your bank, Stripe, Shopify, PayPal, QuickBooks, Xero, other), and the
exact name of the export or menu path you downloaded it from.

**What you ran, and what happened.**

```
quarter-ingest check your-export.csv
```

Paste the output, including the reason on the `quarter-ingest:` line.

**A redacted sample.** The first few rows, with every account number, card number, name, email and address replaced by
`REDACTED` or obvious fakes such as `0000` and `jane@example.com`. Keep the shape: the header row, the separators, and
the columns that matter. A file with the real structure and no real data is the most useful thing you can send.

**What it should become.** What the records should look like, if you know (amounts, dates, which column is what).
