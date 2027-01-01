# u8views

**English** | [Українська](README.uk.md)

A views counter for GitHub profiles: <https://u8views.com>. Sign in with GitHub, add one line to your profile README, and get a live badge
with views per day, week, month and in total, plus charts on your u8views page.

- **Only public data.** We store your GitHub user ID, your username and the view counts.
- **You can leave.** "Delete profile" hides everything at once and erases it after 30 days.
- **Free and open source.**

## Badges

```markdown
[![<username> profile views](https://u8views.com/api/v1/github/profiles/<user id>/views/day-week-month-total-count.svg)](https://u8views.com/github/<username>)
```

The site shows the code with your ID filled in. Other styles: <https://u8views.com/badges>, the JSON API: <https://u8views.com/api>.
A view is one load of the badge by GitHub's image proxy: page loads, not unique visitors.

## Development

Rust (axum, sqlx, askama), PostgreSQL 18, Caddy; plain CSS and three small scripts, no Node. You need Docker and
[just](https://github.com/casey/just); cargo runs in a container.

```sh
just env-init-dev     # local settings from env.example
just dev-build        # the development image, once
just env-up
just migrate-up
just db-seed          # a year of demo data
just run              # http://127.0.0.1:8080
just verify           # everything CI checks
```

To sign in locally without a GitHub OAuth app, set `DEV_GITHUB_USER` in the local settings (see `env.example`).

| Path | What is there |
|---|---|
| `src/`, `templates/`, `tests/` | the service, its pages and badges, the API tests |
| `migrations/` | the database schema, forward only |
| `frontend/` | CSS, scripts and images; `just fe-sync` builds `static/` from them |
| `docs/` | [the decisions](docs/decisions.md), [deployment](docs/deploy.md), [the design system](docs/design-system.md) |

## Contributing

u8views is open source, but not open to code contributions: pull requests are not accepted. Bug reports and questions are welcome in
[issues](https://github.com/u8views/u8views/issues), and the MIT license lets you fork the project. See [CONTRIBUTING.md](CONTRIBUTING.md).

## History

This is the second version of the service. The first one was written in Go: [u8views/go-u8views](https://github.com/u8views/go-u8views).
Thank you to everyone who [contributed](https://github.com/u8views/go-u8views/graphs/contributors) to it:
[VictorPoprozhuk](https://github.com/VictorPoprozhuk), [thevioletto](https://github.com/thevioletto),
[andrew-pavlov-ua](https://github.com/andrew-pavlov-ua), [dmitry-shylov](https://github.com/dmitry-shylov),
[IraIvanishak](https://github.com/IraIvanishak), [javierlinked](https://github.com/javierlinked) and
[Nikhil-Mundhra](https://github.com/Nikhil-Mundhra).

## License

[MIT](LICENSE). Design by [Anastasiia Sihetii](https://github.com/AnastasiiaSihetii), original front-end markup by
[Victor Poprozhuk](https://github.com/VictorPoprozhuk); both commissioned and paid for by the project.
