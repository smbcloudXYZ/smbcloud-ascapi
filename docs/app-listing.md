# Filling a new app's App Store listing

What a first submission asks for, and the command for each. Every write takes
`--dry-run`. Find the ids with `asc apps infos <APP_ID>` and
`asc app-store-versions list <APP_ID>`.

| What App Store Connect asks for | Command |
|---|---|
| Description, keywords, support and marketing URL | `asc app-store-version-localizations update` |
| Copyright | `asc app-store-versions update --copyright` |
| Screenshots | `asc app-screenshot-sets create`, `asc app-screenshots upload` |
| Privacy Policy URL | `asc app-info-localizations update --privacy-policy-url` |
| Content rights | `asc apps update --content-rights` |
| Category | `asc app-infos set-categories --primary` (ids: `asc app-categories list`) |
| Age rating | `asc app-infos age-rating set --file` |
| Review contact and notes | `asc app-store-review-details set` |
| A build | `asc apps upload`, then `asc app-store-versions set-build` |

## Age rating

```sh
asc app-infos age-rating get <APP_INFO_ID> > age.json   # unanswered questions go to stderr
# edit age.json
asc app-infos age-rating set <APP_INFO_ID> --file age.json
```

A field that is missing or `null` is not sent. Nothing is filled in for you,
because the answers are declarations to Apple. `kidsAgeBand` is refused: the
Kids category cannot be undone, so choose it in App Store Connect.

## Website only

- **App Privacy** (the data collection labels). The App Store Connect API has
  no resource for it (checked in spec 4.6.1).
- The Kids category.
- China mainland declarations, see [china-compliance.md](china-compliance.md).
