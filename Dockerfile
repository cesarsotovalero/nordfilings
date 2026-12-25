FROM node:24-trixie-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1.100-slim-trixie AS app
WORKDIR /app
# Build the dependencies on their own first, so that a source change does not rebuild them.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
    && cargo build --release --locked && rm -r src
COPY src ./src
COPY mappings ./mappings
RUN touch src/main.rs src/lib.rs && cargo build --release --locked && mkdir /data

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=app /app/target/release/nordfilings /usr/local/bin/nordfilings
COPY --from=web /web/dist /web
COPY --from=app --chown=nonroot:nonroot /data /data
ENV NORDFILINGS_DATA=/data NORDFILINGS_WEB=/web NORDFILINGS_LISTEN=0.0.0.0:8080
VOLUME /data
EXPOSE 8080
ENTRYPOINT ["nordfilings"]
CMD ["serve"]
