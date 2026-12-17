# Changelog

All notable changes to `geolocation-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## 0.2.0 - 2026-12-17

### Changed

- Builds on Laravel Rust 0.4 (`laravel-rust = "0.4"`), `package-toolkit-for-rust-laravel` 0.2,
  `enums-for-rust-laravel` 0.2 and `http-client-rate-limits-for-rust-laravel` 0.2.

## 0.1.0 - 2026-12-16

### Changed

- `GeolocationFake::install` is `async`: it reads the providers added with `extend` from the API
  it replaces.
- `geolocation()` resolves through the toolkit's `app::resolve`: outside a running application it
  returns `NoApplication`, never a panic.
- Builds on Laravel Rust 0.3 (`laravel-rust = "0.3"`). The gzip CRC-32 check uses `crc32fast`
  (`crc` left Laravel Rust's tree with sqlx).

### Added

- `async_trait` and the enum `Helpers` are re-exported at the crate root, so a host provider or
  `label()` needs no other crate.
- CI runs the doctests (`cargo test --doc`), which `llvm-cov` skips.
- IP, address and reverse lookups through a provider pipeline that falls through unavailable
  providers: a local MaxMind database (with an in-crate reader), the MaxMind web service,
  IP2Location, IPinfo, Google and a configured default, with the PHP twin's requests and readings.
- Per-call scopes: pin providers, override a token, timeout or provider values.
- Custom providers through `GeolocationProvider` and `extend`.
- Travel distances and distance matrices from Google's Routes API.
- A lookup cache with `forget` and a generation-based `flush_cache`.
- `LocationResolved`, `LocationResolutionFailed`, `DistanceResolved` and `DistanceResolutionFailed`
  events.
- Spherical geometry on `Coordinates`: distance, `near`, bearing, midpoint, bounding boxes (across
  the antimeridian and the poles) and point-in-polygon.
- `HasLocation` and `within_radius` for host models, `RequestLocation` for the client's location,
  and the `ValidCoordinates` rule (en, sk).
- `UpdateDatabase` and the `geolocation:db:update` and `geolocation:locate` commands.
- Rate limits per provider through `http-client-rate-limits-for-rust-laravel`, retries, a timeout
  covering the whole response and a 4 MiB body cap; secrets are redacted from every error.
- `GeolocationFake` with the PHP twin's assertions.

### Fixed

- The Routes API request followed redirects, forwarding the `X-Goog-Api-Key` header to another
  host; redirects are now refused and a `3xx` reads as a rejected request.
- Unpacking a MaxMind download is capped at 1 GiB + 16 MiB of output (a gzip bomb filled the disk).
- A corrupt `.mmdb` map with tens of thousands of keys decoded in quadratic time.
- Concurrent cold lookups each read the whole `.mmdb`; the file is now opened once per version.
- `GeolocationFake::install` dropped the providers added with `extend` before it; the fake keeps
  them now, as the PHP twin's fake inherits them.
- The query in an event payload serialized with Rust field names (`ip_address`, `kind`); it now
  uses the PHP twin's (`ipAddress`, `fromLatitude`, `type`).
- A serialized `BoundingBox` didn't deserialize: it reads its own `minLatitude`… form now, and
  refuses out-of-range corners.
- A JSON float with two equally short 17-digit forms (`1781408270006257.25`) rounded up; it takes
  ryu's digits now, as PHP's `json_encode` writes them.
