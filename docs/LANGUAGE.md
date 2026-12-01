# Till language

One word for one thing. A cashier should never have to learn two names for the
same control, especially with the turnover retail sees every year.

These rules follow the POS norm (Shopify Polaris content guidance in
particular), applied to a till used standing up at arm's length.

## Rules

- **Sentence case** for headings, buttons, card titles and notices.
- **No articles in buttons**: "Add product", not "Add a product".
- **No punctuation in labels** unless it is a question. No `&`, no trailing `…`.
- **Verb first** for actions; no "you can", no "please".
- **One noun per concept** — see the glossary below.
- **Never write `(s)`**. Use `state::count_label` for counts.
- **Errors say what happened and the next step**. No "invalid", no blame, no
  jokes, no idioms that will not translate.
- **Field errors name the field exactly as its label does.** "Keep in stock"
  in both places, never "Keep-in-stock" in one.
- **Blocking states name the helper.** "A manager is needed", not
  "Not allowed".

## Glossary

| Word | Meaning | Not |
|---|---|---|
| till | this machine and the app on it | terminal, system |
| shop | the business using it | store |
| product | one thing sold | item (except "cart line") |
| tile | the button on the Sell grid | key, button |
| sale | the recorded transaction | transaction |
| receipt | the printed or copied slip | invoice |
| cashier / manager / owner | the person and their role | user, account |
| restock list | the planned trip | purchase, trip (in copy) |
| warning line | when stock starts calling Low | low-stock level |
| keep in stock | the restock target | target stock |

## Canonical labels

| Action | Label |
|---|---|
| acknowledge a shown secret | Written down |
| add a sellable thing | Add product |
| add staff | Add person |
| save a CSV starter file | Save template |
| open the warning editor | Set warning line |
| confirm a backup | Confirm backup |
| empty the basket | Clear cart |
| clear a selection | Clear selection |
| owner recovery from the lock screen | Forgot the owner password? |
| record a stock movement | Record stock move |

Actions use the role that matches the claim: `toolbar` for commands,
`secondary` for dismissals, `quiet` for fallback routes, `destructive` for
hard-to-undo work, and `primary` once per view. `scripts/check-design-tokens.sh`
rejects count shorthand and retired labels. New labels should be added here
when they name a concept that already has a synonym.
