# AI backend

The small service the app talks to for AI. It signs people in with an emailed code, sells
Basic, Plus and Pro through Stripe, enforces each plan's monthly limits, and forwards AI
requests to OpenAI. Rust (Axum) with Postgres, shipped as one container.

For prototyping it can instead use a free model running on your own computer through
[Ollama](https://ollama.com), with no OpenAI key, Stripe or email account. See
[Try AI for free on your computer](#try-ai-for-free-on-your-computer).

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
| `POST /v1/ai/study` | Tutor chat about the learner's material (pages the app picked, plus picture captions); counts as an AI message |
| `POST /v1/ai/lessons` | A unit of lessons (slides, cards, quizzes) planned from the learner's material; counts as an AI lesson |
| `POST /v1/billing/apple`, `/google` | Not yet (answers 501): in-app purchase comes with the mobile release |

Each AI request checks the plan, a per-account rate limit (20 a minute) and the monthly
OpenAI spending cap, then reserves usage before calling OpenAI and gives it back if the call
fails. Tutor messages, and the tutor's replies, pass OpenAI's moderation check.

## Try AI for free on your computer

This runs everything on one computer: a local model in Ollama, the backend, and the app.
Nothing is paid for and nothing leaves the computer. Card generation, explanations, the
tutor, tutoring from your own PDFs and photos, lesson plans, wrong options and grading all work; sign-in codes print in the backend's terminal
instead of being emailed, and everyone signed in gets Pro limits without a plan.

**What you need:** a laptop with 16 GB of memory (8 GB works with the smaller model below),
about 10 GB of free disk, [Rust](https://rustup.rs), and
[Docker Desktop](https://www.docker.com/products/docker-desktop/) for the database (free for
personal use).

1. **Install Ollama** from [ollama.com/download](https://ollama.com/download) and open it
   once. It runs in the background and listens on `http://localhost:11434`.
2. **Download the model** (several GB, once):

   ```sh
   ollama pull gemma4:e4b
   ```

   On an 8 GB laptop use the smaller `gemma4:e2b` instead and also set
   `OLLAMA_MODEL=gemma4:e2b` in step 4. Check it works with `ollama run gemma4:e4b "hi"`.
3. **Start a database** (once; afterwards `docker start aio-pg`):

   ```sh
   docker run -d --name aio-pg -e POSTGRES_PASSWORD=postgres -p 5432:5432 postgres:16
   ```

4. **Start the backend** from the repository root. macOS or Linux:

   ```sh
   export DATABASE_URL=postgres://postgres:postgres@localhost:5432/postgres
   export IDENTITY_KEY=$(openssl rand -hex 32) DATA_KEY=$(openssl rand -hex 32)
   export DEV_MODE=1 DEV_FREE_AI=1
   cargo run -p study-backend
   ```

   Windows (PowerShell):

   ```powershell
   $env:DATABASE_URL="postgres://postgres:postgres@localhost:5432/postgres"
   $env:IDENTITY_KEY=-join (1..32 | % { '{0:x2}' -f (Get-Random -Max 256) })
   $env:DATA_KEY=-join (1..32 | % { '{0:x2}' -f (Get-Random -Max 256) })
   $env:DEV_MODE="1"; $env:DEV_FREE_AI="1"
   cargo run -p study-backend
   ```

   It says `AI runs on the local Ollama model gemma4:e4b` and `listening on 0.0.0.0:8787`.
   New random keys each run are fine here; you just sign in again.
5. **Open the app** (a CI build or `npm run tauri dev` in `app/`). Under Settings → AI the
   AI server is `http://localhost:8787` by default. Sign in with any email: the 6-digit code
   appears in the backend's terminal as `[dev] sign-in code: ...`. The plan shows as Pro,
   free in developer mode.

**Speed.** Without a graphics card a batch of cards can take a minute or two; explanations
take a few seconds. Small models also make more mistakes than OpenAI's, so expect to fix
more cards on the review screen. Thinking models (such as `qwen3`) can be faster with
`OLLAMA_THINK=false`.

**Lessons from your material.** A lesson plan sends up to about 12,000 characters of your
pages and writes a long answer, which can be too much for the default 8,192-token context.
If lessons come back with an error, ask for fewer lessons at a time, or give the model more
room with `OLLAMA_NUM_CTX=16384` (uses more memory). Planning 3 lessons can take a few
minutes without a graphics card.

**Limits of local mode.** Ollama has no moderation check, so the tutor's safety filter is off.
That is why the server only accepts `AI_PROVIDER=ollama` and `DEV_FREE_AI` together with
`DEV_MODE=1`, which production never sets.

**Switching to OpenAI later** needs no code change: set `AI_PROVIDER=openai` and
`OPENAI_API_KEY`, and the `OPENAI_MODEL_*` settings apply again.

## Run it locally with OpenAI

```sh
docker run -d --name aio-pg -e POSTGRES_PASSWORD=postgres -p 5432:5432 postgres:16
export DATABASE_URL=postgres://postgres:postgres@localhost:5432/postgres
export IDENTITY_KEY=$(openssl rand -hex 32) DATA_KEY=$(openssl rand -hex 32)
export DEV_MODE=1 AI_PROVIDER=openai OPENAI_API_KEY=sk-...  # dev mode prints sign-in codes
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
