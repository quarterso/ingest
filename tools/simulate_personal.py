#!/usr/bin/env python3
"""Simulated personal bank and card statements with an answer key, for testing Quarter Personal without anyone's
real files (Martin, 2026-12-04: "run simulated tests").

    python3 -I tools/simulate_personal.py [--out simulated/personal] [--seed 7]

Writes, for each of four made-up people, twelve months of statements in five layouts:

- `checking-signed.csv`: Date, Description, Amount (debits negative)
- `checking-debit-credit.csv`: Date, Description, Debit, Credit (two unsigned columns)
- `card-positive.csv`: Transaction Date, Post Date, Description, Category, Type, Amount (charges POSITIVE,
  payments negative)
- `card-signed.csv`: Date, Description, Amount (charges negative)
- `checking.ofx`: the same checking account as OFX 1.x SGML

plus two overlapping downloads of the card (`card-positive-q1.csv`, months 1 to 4, and `card-positive-q1b.csv`,
months 3 to 6), so a reader must count shared lines once.

`answers.json` per person lists what a correct `recurring` check finds: every recurring payee with its cadence
and typical amount, each price rise with its old and new line, each duplicate pair, each fee line, each refund of
a subscription, and the one-offs that must NOT be called recurring. Every line reference is (file, line number),
header = line 1.

Every name and number is made up. Merchant names are invented, never a real company. Nothing here is real data.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import random
from pathlib import Path

PEOPLE = ["avery", "blake", "casey", "drew"]
START = dt.date(2025, 12, 1)
MONTHS = 12

# (payee as printed, cadence, day of month or weekday, amount in cents, account)
SUBSCRIPTIONS = [
    ("STREAMFLIX.EXAMPLE", "monthly", 31, 1599, "card"),  # the 31st: short months bill on the last day
    ("CLOUDBOX STORAGE", "monthly", 3, 299, "card"),
    ("TUNEWAVE MUSIC", "monthly", 14, 1099, "card"),
    ("FITGYM CLUB", "monthly", 1, 4500, "checking"),
    ("NEWSDAILY DIGITAL", "yearly", 20, 9900, "card"),
    ("MEALKIT WEEKLY", "weekly", 0, 6299, "card"),  # weekday 0 = Monday
]
UTILITY = ("CITY POWER AND LIGHT", "monthly", 12, (6000, 14000), "checking")  # variable, never a price rise
SALARY = ("ACME WORKS PAYROLL", "biweekly", 4, 312500, "checking")
RENT = ("MAPLE COURT RENT", "monthly", 1, 185000, "checking")
ONE_OFFS = ["HARBOR HARDWARE", "BLUE DOOR BISTRO", "PEAK OUTDOOR GEAR", "CORNER BOOKS", "SKYLINE AIR"]
COFFEE = "BEAN THERE COFFEE #{store}"  # store number changes: the same payee
FEES = [("MONTHLY SERVICE FEE", 1200, "checking"), ("FOREIGN TRANSACTION FEE", 287, "card"),
        ("OVERDRAFT FEE", 3500, "checking"), ("LATE PAYMENT FEE", 2900, "card")]


def last_day(y: int, m: int) -> int:
    nxt = dt.date(y + (m == 12), m % 12 + 1, 1)
    return (nxt - dt.timedelta(days=1)).day


def month_iter():
    y, m = START.year, START.month
    for _ in range(MONTHS):
        yield y, m
        y, m = (y + 1, 1) if m == 12 else (y, m + 1)


def build(person: str, rng: random.Random):
    """Transactions as dicts, and the answer key in terms of transaction ids."""
    tx: list[dict] = []
    key = {"recurring": [], "price_rise": [], "duplicate": [], "fee": [], "refund": [], "not_recurring": []}

    def add(date, payee, cents, account, **kw):
        t = {"id": len(tx), "date": date, "payee": payee, "cents": cents, "account": account, **kw}
        tx.append(t)
        return t["id"]

    end = dt.date(*list(month_iter())[-1], 1).replace(day=last_day(*list(month_iter())[-1]))
    rise_payee = rng.choice(["STREAMFLIX.EXAMPLE", "TUNEWAVE MUSIC"])
    rise_month = 7
    for payee, cadence, day, cents, account in SUBSCRIPTIONS:
        ids = []
        if cadence == "monthly":
            for i, (y, m) in enumerate(month_iter()):
                amt = cents + (200 if payee == rise_payee and i >= rise_month else 0)
                ids.append(add(dt.date(y, m, min(day, last_day(y, m))), payee, -amt, account))
        elif cadence == "yearly":
            ids.append(add(dt.date(START.year, START.month, day), payee, -cents, account))
        elif cadence == "weekly":
            d = START + dt.timedelta(days=(day - START.weekday()) % 7)
            while d <= end:
                ids.append(add(d, payee, -cents, account))
                d += dt.timedelta(days=7)
        key["recurring"].append({"payee": payee, "cadence": cadence, "typical_cents": cents, "tx": ids})
        if payee == rise_payee:
            key["price_rise"].append({"payee": payee, "old_cents": cents, "new_cents": cents + 200,
                                      "old_tx": ids[rise_month - 1], "new_tx": ids[rise_month]})
    # The yearly one appears once in a 12-month window: it must be named as a yearly candidate only if the
    # check is told about a prior year. Here it is one hit, so a correct check does NOT call it recurring.
    yearly = next(r for r in key["recurring"] if r["cadence"] == "yearly")
    key["recurring"].remove(yearly)
    key["not_recurring"].append({"payee": yearly["payee"], "why": "one hit in the window", "tx": yearly["tx"]})

    ids = []
    for y, m in month_iter():
        ids.append(add(dt.date(y, m, UTILITY[2]), UTILITY[0], -rng.randint(*UTILITY[3]), UTILITY[4]))
    key["recurring"].append({"payee": UTILITY[0], "cadence": "monthly", "variable": True, "tx": ids})

    ids, d = [], START + dt.timedelta(days=(SALARY[2] - START.weekday()) % 7)
    while d <= end:
        ids.append(add(d, SALARY[0], SALARY[3], "checking"))
        d += dt.timedelta(days=14)
    key["recurring"].append({"payee": SALARY[0], "cadence": "biweekly", "income": True, "tx": ids})
    ids = [add(dt.date(y, m, 1), RENT[0], -RENT[3], "checking") for y, m in month_iter()]
    key["recurring"].append({"payee": RENT[0], "cadence": "monthly", "typical_cents": RENT[3], "tx": ids})

    for y, m in month_iter():
        for _ in range(rng.randint(3, 6)):
            add(dt.date(y, m, rng.randint(1, last_day(y, m))), COFFEE.format(store=rng.randint(1000, 9999)),
                -rng.randint(350, 900), "card")
    for name in ONE_OFFS:
        y, m = rng.choice(list(month_iter()))
        i = add(dt.date(y, m, rng.randint(1, 28)), name, -rng.randint(2000, 40000), "card")
        key["not_recurring"].append({"payee": name, "why": "one purchase", "tx": [i]})
    # One two-hit monthly that is too young to call recurring.
    y, m = list(month_iter())[-2]
    two = [add(dt.date(y, m, 9), "PIXELPRINT CLOUD", -499, "card"),
           add(dt.date(*list(month_iter())[-1], 9), "PIXELPRINT CLOUD", -499, "card")]
    key["not_recurring"].append({"payee": "PIXELPRINT CLOUD", "why": "two monthly hits only", "tx": two})

    for name, cents, account in FEES:
        y, m = rng.choice(list(month_iter()))
        key["fee"].append({"payee": name, "tx": add(dt.date(y, m, rng.randint(2, 27)), name, -cents, account)})

    # A duplicate: the same one-off charged twice two days apart.
    y, m = list(month_iter())[4]
    a = add(dt.date(y, m, 10), "LAKESIDE PHARMACY", -2350, "card")
    b = add(dt.date(y, m, 12), "LAKESIDE PHARMACY", -2350, "card")
    key["duplicate"].append({"payee": "LAKESIDE PHARMACY", "tx": [a, b]})
    # A refund of one month of a subscription: never a price change, never a new recurring payee.
    y, m = list(month_iter())[5]
    key["refund"].append({"payee": "CLOUDBOX STORAGE", "tx": add(dt.date(y, m, 6), "CLOUDBOX STORAGE", 299, "card")})
    tx.sort(key=lambda t: (t["date"], t["id"]))
    return tx, key


def money(cents: int) -> str:
    sign = "-" if cents < 0 else ""
    return f"{sign}{abs(cents) // 100}.{abs(cents) % 100:02d}"


def write_person(out: Path, person: str, rng: random.Random) -> dict:
    tx, key = build(person, rng)
    d = out / person
    d.mkdir(parents=True, exist_ok=True)
    where: dict[int, list] = {}

    def write(name, header, rows):
        lines = [header] + [r for _, r in rows]
        (d / name).write_text("\n".join(lines) + "\n")
        for n, (tid, _) in enumerate(rows, start=2):
            where.setdefault(tid, []).append([name, n])

    chk = [t for t in tx if t["account"] == "checking"]
    card = [t for t in tx if t["account"] == "card"]
    write("checking-signed.csv", "Date,Description,Amount",
          [(t["id"], f"{t['date']:%m/%d/%Y},{t['payee']},{money(t['cents'])}") for t in chk])
    write("checking-debit-credit.csv", "Date,Description,Debit,Credit",
          [(t["id"], f"{t['date']:%Y-%m-%d},{t['payee']},{money(-t['cents']) if t['cents'] < 0 else ''},"
                     f"{money(t['cents']) if t['cents'] > 0 else ''}") for t in chk])
    def card_row(t):
        post = t["date"] + dt.timedelta(days=1)
        kind = "Sale" if t["cents"] < 0 else "Return"
        return f"{t['date']:%m/%d/%Y},{post:%m/%d/%Y},{t['payee']},Shopping,{kind},{money(-t['cents'])}"
    write("card-positive.csv", "Transaction Date,Post Date,Description,Category,Type,Amount",
          [(t["id"], card_row(t)) for t in card])
    write("card-signed.csv", "Date,Description,Amount",
          [(t["id"], f"{t['date']:%Y-%m-%d},{t['payee']},{money(t['cents'])}") for t in card])
    months = [dt.date(y, m, 1) for y, m in month_iter()]
    q1 = [t for t in card if months[0] <= t["date"] < months[4]]
    q1b = [t for t in card if months[2] <= t["date"] < months[6]]
    write("card-positive-q1.csv", "Transaction Date,Post Date,Description,Category,Type,Amount",
          [(t["id"], card_row(t)) for t in q1])
    write("card-positive-q1b.csv", "Transaction Date,Post Date,Description,Category,Type,Amount",
          [(t["id"], card_row(t)) for t in q1b])
    ofx = ["OFXHEADER:100", "DATA:OFXSGML", "VERSION:102", "SECURITY:NONE", "ENCODING:USASCII",
           "CHARSET:1252", "COMPRESSION:NONE", "OLDFILEUID:NONE", "NEWFILEUID:NONE", "",
           "<OFX><BANKMSGSRSV1><STMTTRNRS><TRNUID>1<STATUS><CODE>0<SEVERITY>INFO</STATUS><STMTRS><CURDEF>USD",
           "<BANKACCTFROM><BANKID>000000000<ACCTID>0000000000<ACCTTYPE>CHECKING</BANKACCTFROM>",
           f"<BANKTRANLIST><DTSTART>{months[0]:%Y%m%d}<DTEND>{months[-1]:%Y%m}28"]
    for t in chk:
        ofx.append(f"<STMTTRN><TRNTYPE>{'DEBIT' if t['cents'] < 0 else 'CREDIT'}<DTPOSTED>{t['date']:%Y%m%d}"
                   f"<TRNAMT>{money(t['cents'])}<FITID>{person}-{t['id']}<NAME>{t['payee'][:32]}</STMTTRN>")
        where.setdefault(t["id"], []).append(["checking.ofx", len(ofx)])
    ofx.append("</BANKTRANLIST><LEDGERBAL><BALAMT>0.00<DTASOF>20261130</LEDGERBAL></STMTRS></STMTTRNRS>"
               "</BANKMSGSRSV1></OFX>")
    (d / "checking.ofx").write_text("\n".join(ofx) + "\n")

    def lines(ids):
        return [where[i] for i in (ids if isinstance(ids, list) else [ids])]
    answers = {"person": person, "made_up": True, "window": [str(months[0]), str(months[-1])],
               "overlap": {"files": ["card-positive-q1.csv", "card-positive-q1b.csv"],
                           "shared_lines": len({t["id"] for t in q1} & {t["id"] for t in q1b})}}
    for k, items in key.items():
        answers[k] = [{**{x: v for x, v in it.items() if x not in ("tx", "old_tx", "new_tx")},
                       **({"lines": lines(it["tx"])} if "tx" in it else {}),
                       **({"old": lines(it["old_tx"]), "new": lines(it["new_tx"])} if "old_tx" in it else {})}
                      for it in items]
    (d / "answers.json").write_text(json.dumps(answers, indent=1) + "\n")
    return {"person": person, "transactions": len(tx), "files": sorted(p.name for p in d.iterdir())}


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default="simulated/personal")
    ap.add_argument("--seed", type=int, default=7)
    a = ap.parse_args()
    out = Path(a.out)
    rng = random.Random(a.seed)
    summary = [write_person(out, p, rng) for p in PEOPLE]
    (out / "SUMMARY.json").write_text(json.dumps({"seed": a.seed, "people": summary}, indent=1) + "\n")
    print(f"simulated {len(PEOPLE)} people, {sum(s['transactions'] for s in summary)} transactions, in {out}")


if __name__ == "__main__":
    main()
