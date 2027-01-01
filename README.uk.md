# u8views

[English](README.md) | **Українська**

Лічильник переглядів для профілів GitHub: <https://u8views.com>. Увійдіть через GitHub, додайте один рядок до README свого профілю й отримайте
живий бейдж із переглядами за день, тиждень, місяць і весь час, а ще графіки на своїй сторінці u8views.

- **Лише публічні дані.** Ми зберігаємо ваш ID користувача GitHub, ім'я користувача й кількість переглядів.
- **Ви можете піти будь-коли.** Кнопка "Delete profile" одразу приховує все, а за 30 днів дані стираються.
- **Безкоштовно і з відкритим кодом.**

## Бейджі

```markdown
[![<username> profile views](https://u8views.com/api/v1/github/profiles/<user id>/views/day-week-month-total-count.svg)](https://u8views.com/github/<username>)
```

Сайт показує цей код уже з вашим ID. Інші стилі: <https://u8views.com/badges>, JSON API: <https://u8views.com/api>.
Один перегляд — це одне завантаження бейджа через проксі зображень GitHub: рахуємо завантаження сторінки, а не унікальних відвідувачів.

## Розробка

Rust (axum, sqlx, askama), PostgreSQL 18, Caddy; звичайний CSS і три невеликі скрипти, без Node. Потрібні Docker і
[just](https://github.com/casey/just); cargo працює в контейнері.

```sh
just env-init-dev     # локальні налаштування з env.example
just dev-build        # образ для розробки, один раз
just env-up
just migrate-up
just db-seed          # демонстраційні дані за рік
just run              # http://127.0.0.1:8080
just verify           # усе, що перевіряє CI
```

Щоб увійти локально без GitHub OAuth app, задайте `DEV_GITHUB_USER` у локальних налаштуваннях (див. `env.example`).

| Шлях | Що там |
|---|---|
| `src/`, `templates/`, `tests/` | сервіс, його сторінки й бейджі, тести API |
| `migrations/` | схема бази даних, лише вперед |
| `frontend/` | CSS, скрипти й зображення; `just fe-sync` збирає з них `static/` |
| `docs/` | [рішення](docs/decisions.md), [деплой](docs/deploy.md), [дизайн-система](docs/design-system.md) (англійською) |

## Участь у проєкті

Код u8views відкритий, але сторонніх змін до нього ми не приймаємо: pull request-и не розглядаються. Повідомлення про помилки й запитання
вітаємо в [issues](https://github.com/u8views/u8views/issues), а ліцензія MIT дозволяє зробити форк. Докладніше: [CONTRIBUTING.md](CONTRIBUTING.md).

## Історія

Це друга версія сервісу. Перша була написана на Go: [u8views/go-u8views](https://github.com/u8views/go-u8views). Дякуємо всім, хто
[долучився](https://github.com/u8views/go-u8views/graphs/contributors) до неї: [VictorPoprozhuk](https://github.com/VictorPoprozhuk),
[thevioletto](https://github.com/thevioletto), [andrew-pavlov-ua](https://github.com/andrew-pavlov-ua),
[dmitry-shylov](https://github.com/dmitry-shylov), [IraIvanishak](https://github.com/IraIvanishak),
[javierlinked](https://github.com/javierlinked) і [Nikhil-Mundhra](https://github.com/Nikhil-Mundhra).

## Ліцензія

[MIT](LICENSE). Дизайн: [Anastasiia Sihetii](https://github.com/AnastasiiaSihetii), початкова верстка:
[Victor Poprozhuk](https://github.com/VictorPoprozhuk); обидві роботи замовив і оплатив проєкт.
