# Build context is the repository root: docker build -f services/match-api/Dockerfile .
FROM rust:1.100-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY fixtures ./fixtures
COPY schemas ./schemas
COPY tests ./tests
COPY docs/CALIBRATION_SPECIFICATION.md ./docs/CALIBRATION_SPECIFICATION.md
RUN cargo build --release --locked -p match-runner -p native-agent -p verifier

FROM node:22-slim
WORKDIR /app
COPY --from=build /src/target/release/match-runner /src/target/release/native-agent /src/target/release/verifier /app/bin/
COPY --from=build /src/fixtures/golden/retail/ruleset-0.9.p20.json /app/ruleset-0.9.p20.json
COPY services/match-api/server.mjs /app/server.mjs
ENV PORT=8080 MATCH_BIN_DIR=/app/bin
USER node
EXPOSE 8080
CMD ["node", "/app/server.mjs"]
