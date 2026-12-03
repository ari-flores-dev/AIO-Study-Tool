# AI backend

The small service the app talks to for AI. It signs people in with an emailed code, sells
Basic, Plus and Pro through Stripe, enforces each plan's monthly limits, and forwards AI
requests to OpenAI. Rust (Axum) with Postgres, shipped as one container.

## What it stores

Only what it needs to sell AI and enforce limits (see `migrations/0001_initial.sql`):

| Data | How |
| --- | --- |
| Account | A random id |
| Sign-in email | Never stored. Only a keyed hash (HMAC under `IDENTITY_KEY`), enough to recognise the same person next time |
| Plan | Tier, status and period dates, copied from Stripe |
| Stripe customer and subscription ids | Encrypted with AES-256-GCM under `DATA_KEY` |
| Usage | Three counters per billing month; deleted after 13 months |
| Trial used | The keyed hash and a date, kept 12 months so a trial can't be restarted by deleting the account |
| OpenAI spend | Token totals per model per month, with no account id |

No names, no study material, no IP addresses. AI request text is held in memory only while
the request runs, and is never logged (logs carry method, path, status and timing). OpenAI
calls use the Responses API with `store: false` and send everything inline, never through the
Files or Batch APIs, which zero data retention doesn't cover. There is no endpoint that lists
people; `GET /v1/admin/stats` shows aggregate numbers only.

## Endpoints

| Endpoint | What |
| --- | --- |
| `POST /v1/auth/email/start`, `/verify` | Email a 6-digit code, then trade it for a 90-day token |
| `POST /v1/auth/sign-out`, `DELETE /v1/account` | Sign out; delete the account (ends a Stripe subscription at once) |
| `GET /v1/me` | Plan, usage and limits |
| `POST /v1/trial` | 7 days of Plus, no card, once per email |
| `POST /v1/billing/checkout`, `/portal` | Stripe Checkout (Managed Payments) and the Customer Portal |
| `POST /v1/billing/cancel`, `/resume` | One-click cancel (AI lasts to the end of the period) and undo |
| `POST /v1/webhooks/stripe` | Subscription updates from Stripe (signature checked) |
| `POST /v1/ai/cards` | Cards from one chunk of text the device extracted |
| `POST /v1/ai/explain`, `/tutor`, `/distractors`, `/grade` | Explanations, tutor chat, wrong options, grading typed answers |
| `POST /v1/billing/apple`, `/google` | Not yet (answers 501): in-app purchase comes with the mobile release |

Each AI request checks the plan, a per-account rate limit (20 a minute) and the monthly
OpenAI spending cap, then reserves usage before calling OpenAI and gives it back if the call
fails. Tutor messages, and the tutor's replies, pass OpenAI's moderation check.

## Run it locally

```sh
docker run -d --name aio-pg -e POSTGRES_PASSWORD=postgres -p 5432:5432 postgres:16
export DATABASE_URL=postgres://postgres:postgres@localhost:5432/postgres
export IDENTITY_KEY=$(openssl rand -hex 32) DATA_KEY=$(openssl rand -hex 32)
export DEV_MODE=1 OPENAI_API_KEY=sk-...      # dev mode prints sign-in codes to the console
cargo run -p study-backend                   # listens on :8787; the app's default in dev
```

Tests need a Postgres to run against (each test uses its own schema):

```sh
TEST_DATABASE_URL=$DATABASE_URL cargo test -p study-backend
```

## Going live: what Ari needs to set up

1. **A host.** Any platform that runs a container with managed Postgres works (Fly.io,
   Render, Railway, AWS). Build with `docker build -f backend/Dockerfile .` from the repository
   root, run two instances behind the platform's load balancer, point its health check at
   `GET /healthz`, and put every variable from `.env.example` in its secret store.
2. **OpenAI.** A paid API organization, a project API key (`OPENAI_API_KEY`), zero data
   retention switched on under Settings → Organization → Data controls, and a monthly
   spending limit on the OpenAI side as well as `OPENAI_MONTHLY_CAP_USD` here. Check the
   model ids in `.env.example` against the models page the week you launch.
3. **Stripe with Managed Payments.** Create three products (Basic, Plus, Pro) with a tax code
   marked "Eligible for Managed Payments", each with a monthly and a yearly recurring price
   ($4.99/$39.99, $9.99/$79.99, $19.99/$159.99), and copy the six price ids. Add a webhook
   endpoint for `https://<your server>/v1/webhooks/stripe` with the events
   `checkout.session.completed` and `customer.subscription.created`, `.updated`, `.deleted`,
   `.paused`, `.resumed`, and copy its signing secret. In the Customer Portal settings, allow
   cancelling and switching between the three plans (prorated).
4. **Email.** A [Resend](https://resend.com) account with your domain verified, for the
   sign-in codes (`RESEND_API_KEY`, `EMAIL_FROM`).
5. **Three small web pages** for after checkout, after cancelling checkout, and after the
   billing portal (they can just say "you can go back to the app").
6. **The app.** Build releases with `AIO_AI_SERVER=https://<your server>` set, so installs
   talk to your backend. Without it the app points at `http://localhost:8787` (people can
   also change it under Settings → AI → AI server).

Two keys need special care: `IDENTITY_KEY` and `DATA_KEY`. Generate each once with
`openssl rand -hex 32`, keep them only in the secret store (with a backup), and never change
them: a new `IDENTITY_KEY` means nobody can get back into their account.
