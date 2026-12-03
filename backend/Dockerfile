# The AI backend as a container. Build from the repository root:
#   docker build -f backend/Dockerfile -t aio-study-backend .
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p study-backend

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 backend
COPY --from=build /src/target/release/study-backend /usr/local/bin/study-backend
USER backend
ENV BIND_ADDR=0.0.0.0:8787
EXPOSE 8787
# Point the host's health check at GET /healthz.
CMD ["study-backend"]
