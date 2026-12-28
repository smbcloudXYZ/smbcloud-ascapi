# Onde Store

`asc onde-store` manages apps on [Onde Store Connect](https://connect.ondestore.com): the listing,
GitHub release imports, submission and release. It does not use the App Store Connect key.

## The key

Sign in, open **Users and Access**, and create an API key. It is shown once. Keep it in a file only
you can read, or in `ONDE_STORE_API_KEY`:

```sh
asc onde-store --key-file ~/.ondestore/key me
```

There is no option that takes the key itself, so it doesn't end up in shell history. It is sent only
over HTTPS (or HTTP to this machine, with `--url`, for testing).

A key acts as your account and lasts a year. Revoke it on the same page.

## Publishing a release

Builds are GitHub releases; nothing is uploaded. Linking a repository and importing from it are
limited to the store operator for now.

```sh
asc onde-store apps create --bundle-id com.example.App --name "Example" --category productivity
asc onde-store apps update com.example.App --description-file description.txt \
  --support-url https://example.com/support --privacy-url https://example.com/privacy --price free
asc onde-store apps set-source com.example.App --repo owner/name --tag-prefix app-v
asc onde-store releases com.example.App
asc onde-store versions import com.example.App --tag app-v1.2.0
asc onde-store versions update com.example.App 1.2.0 --whats-new "Faster to start."
asc onde-store versions submit com.example.App 1.2.0
```

A reviewer then approves the version in the browser. There is no command for that. After approval,
unless you submitted with `--auto-release`:

```sh
asc onde-store versions release com.example.App 1.2.0
```

Every change is read back and compared, and `--dry-run` prints the requests without sending them.
