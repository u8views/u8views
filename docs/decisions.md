# Decisions

How the service works and why. The code points here by the names of the sections; when a decision changes, change it here in the same commit.
One has its own record: [the view counters](view-counters.md). The rules of the front end: [design-system.md](design-system.md).
How it is deployed: [deploy.md](deploy.md).

## Scope

- One package with one binary, `mainserver`. A workspace or a second binary only when there is a real need.
- GitHub is the only provider that is implemented. The list of providers is fixed (`GIT_PROVIDER`), each with its own OAuth application;
  arbitrary instances are out of scope.
- The site is in English, localization is not planned. Every text is in `src/text.rs`.
- MIT for the whole repository, the design and the markup included. The exception is the Inter font (OFL, `frontend/README.md`).

## Data and migrations

- `migrations/` is the source of truth. Migrations only go forward and are applied by `just migrate-up` with the role that owns the schema.
  The service connects as `u8views_app`, which can only read and write rows (`scripts/db/app_role.sql`).
- `just migrations-check` applies them to a scratch database and runs `scripts/sql-checks/`.
- The application passes the time to SQL; the database never reads its own clock.

## Counting views

- A view is one load of the badge by GitHub's image proxy (`User-Agent: github-camo*`). Browsers, crawlers and `curl` only read the numbers.
- The windows slide: `day` is 24 hours, `week` 7 days, `month` one calendar month, all from the start of the current hour, so nothing drops
  to zero at midnight. The current hour comes on top, so a day is 24 full hours and the started one; the active profiles of `/stats` use the
  same windows. On the 29th to the 31st the month before may be shorter: then its last day is taken (31 March gives 28 February).
- Above 1024 views an hour a badge becomes a 1×1 pixel (`HOUR_VIEWS_PIXEL_LIMIT`).
- **The addresses of the badges and of the JSON never change:** they are in other people's READMEs.
- An `.svg` answers with a badge for errors too: "profile not found" has the status **200**, because Camo replaces everything but 2xx. A
  database failure is 500. The `.json` answers 404 and 500 with `error_message`.
- Every view stays counted, also the automated ones: in July 2025 one profile got 2.3M in two weeks, and we cannot tell who sent them. Only
  the monthly chart of `/stats` and the views per profile in its table take at most 10 000 views a month from one profile
  (`CHART_VIEWS_PER_PROFILE`), or that month would flatten the others and its average would describe nobody. The views in the table are
  all of them. Leaving out the top 5 profiles was worse: it took 10 to 28% from a usual month and kept the other spikes.
- Another provider needs research first: does it have an image proxy, and with what `User-Agent`? A profile README is known on GitLab
  (`<username>/<username>`), Codeberg and gitea.com (`<username>/.profile`), not on Bitbucket, SourceHut and Gitee.

## Sign-in

- OAuth without any scope, with PKCE and `state` in a cookie. The GitHub token is used once and is not stored.
- `DEV_GITHUB_USER=login:id` signs in locally without GitHub; outside development the service does not start with it.

## README checks and the guide

`profile_readme_checks` remembers whether the profile repository exists and whether its README has our counter. The row appears at sign-in; the
worker (`src/readme.rs`) reads the public README and looks for `//{SITE_HOST}/api/v1/`.

- Again after a day when the counter is there, after 6 hours when it is not, after an hour when the check failed. Also at sign-in and when
  the person comes back to the page, at most once a minute: the attempt is stored before GitHub is asked, so parallel requests ask once. Profiles that wait for erasure are not checked.
- `GITHUB_API_TOKEN` has no permissions and only raises the API limit: without it there are 60 requests an hour. An expired token (401) stops
  the checks for an hour with an error in the log: replace it and restart.
- The same answer names the default branch (`readme_branch`) and the file (`readme_path`): GitHub's editor needs both in the address
  (`edit/HEAD` is a 404, on `blob/HEAD` the file cannot be edited, and `readme.md` is not `README.md`). A branch without a file means that there
  is no README: the guide links to GitHub's form for a new file. While nothing is known it links to `README.md` on `main`.
- A README over 1 MB comes without its text: that is a failed check, not a README without the counter.
- The guide (`src/guide.rs`, the pure function `stage`): the server marks the steps that are done. Counted views weigh more than the README
  check. Once the counter works the steps are folded; what the person chose is kept in `localStorage`.

## Pull requests with the counter

The project may open one pull request, by hand, in the profile repository of somebody who signed up and has no counter. This code does not do
it and stores nothing about it. The records (number, state, dates) are kept outside this service, so `/privacy` names them although there is no
table for them here, and they have to be erased there when a profile is deleted. The promises are on the site (`/faq`, `/privacy`): only people who
signed up, one per person, never again after it was closed.

## Admin

- Web only, `/admin`: finds a profile by its current or an earlier username or by the GitHub ID, hidden ones too, and deletes it when its owner
  asked by email. There is nothing else in it.
- We do not know the email addresses of our users, so a letter proves nothing by itself: its author first shows that the GitHub account is theirs.
  Otherwise anybody could switch off the badge of somebody else.
- Open to the accounts in `ADMIN_GITHUB_IDS` (numeric ids); for everybody else it is a 404. In development every signed-in user is an admin.
- Every deletion adds a row to `admin_actions` in the same transaction, without the letter or the address. The role of the service can only
  insert there (`scripts/db/app_role.sql`). The limit of that: a broken service could add a false row, or erase a profile with its rows.
- An admin types the username to confirm and cannot delete their own profile from here.

## Deleting a profile

- `/delete` explains, asks to confirm with GitHub (the same OAuth flow, valid for 10 minutes), then a POST with a CSRF token, then `/deleted`.
- `profile::request_deletion` hides the profile and ends its sessions in one transaction. The page and the badge stop at once.
- Signing in within 30 days restores it. After that `src/erasure.rs` erases the profiles every hour, one per statement, and the cascade
  removes the rest. Signing in during the erasure wins.
- There is **no** journal of erasures: a hash of a numeric id can be guessed.
- The totals of `/stats` include a hidden profile until it is erased.
- Every table with data of a user has a way to delete it; foreign keys to `profiles` are always `ON DELETE CASCADE`.
- The only copies of the database are the dumps made before an upgrade; `/privacy` says so.

## Front end

- No bundler and no Node: `just fe-sync` builds `static/` from `frontend/`. The rules are in [design-system.md](design-system.md).
- The CSP allows no inline styles and scripts; `<script>` only with `src` or as `application/ld+json`.
- The charts are SVG made by the server (`src/chart.rs`). The expensive queries of `/stats` are cached for 10 minutes (`InsightsCache`).
- `just db-seed` makes a year of demo data. It refuses to run on the real site.

## Search engines

- Profiles without views are `noindex` and not in the sitemap. There is no `lastmod`: we do not know the exact date.
- A renamed profile answers 301 with `Cache-Control: no-cache`; otherwise a browser would go in circles after the old name came back.
- The title, the description and `og:*` of every page are written by the macro `ui::page_meta`.

## Security

- Sessions are on the server: the cookie has a random id, the database only its SHA-256. `HttpOnly; SameSite=Lax; Secure`. CSRF on every POST.
- Outside `ENVIRONMENT=development` the service refuses to start with a placeholder or a secret shorter than 32 characters (`src/env.rs`).
- Sign-in (`src/guard.rs`): 20 requests a minute per client, by the last entry of `X-Forwarded-For`, in memory, so there can be only one copy of
  the service. A code that does not look like one of GitHub is refused without asking GitHub; at most 10 exchanges at once, and a pause of 30
  seconds after 5 failures in a row. Behind a proxy such as Cloudflare set `trusted_proxies` and `client_ip_headers` in the `Caddyfile` first.
- `cargo`, `cargo-deny` and `sqlx-cli` run only in the `app` container, without root, secrets or the rest of the repository: dependencies run
  build scripts.

## Servers

- One small server: 1 vCPU, 1 GB of memory, about 50 GB of disk. This is why the pool of connections and the PostgreSQL buffers are small.
- There is no permanent staging server. One can be made when it is needed (`U8VIEWS_TARGET=staging`, [deploy.md](deploy.md)): its own OAuth
  application and secrets, only test accounts, and `noindex`.
- Opening the Camo address of somebody's badge counts a view: do not use real profiles to check it.
- If Camo answers 502: `docker logs u8views_caddy | grep -i camo`. Nothing there means that Camo does not reach the server: look at the firewall.

## Not done

- **Custom badges** (color, label, style, dark variant, short numbers). A new address would read saved settings; the old ones stay as they are. The
  label only from the database, never from the URL: otherwise anyone could make an image with any text on our domain. No columns in
  `profile_view_counters` for it (HOT updates, [view-counters.md](view-counters.md)). An initial value of the counter will not be possible.
- **Other providers**: GitLab, Codeberg, gitea.com.
- **Rate limits for badges**: when there is a reason for them.
- **Stars of the repository** on the site: the widget of others is blocked by our CSP.
