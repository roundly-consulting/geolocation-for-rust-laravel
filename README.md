<!-- roundly-hero:start -->
<p align="center">
  <a href="https://roundly-consulting.com/open-source/docs/geolocation-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=geolocation-for-rust-laravel">
    <img src="art/hero.png" alt="Geolocation for Rust Laravel — Roundly open source" width="100%">
  </a>
</p>
<!-- roundly-hero:end -->

<!-- roundly-badges:start -->
<p align="center">
  <a href="https://crates.io/crates/geolocation-for-rust-laravel"><img src="https://img.shields.io/crates/v/geolocation-for-rust-laravel?style=flat-square&label=release" alt="Latest release"></a>
  <a href="https://docs.rs/geolocation-for-rust-laravel"><img src="https://img.shields.io/docsrs/geolocation-for-rust-laravel?style=flat-square&label=docs.rs" alt="docs.rs"></a>
  <a href="https://github.com/roundly-consulting/geolocation-for-rust-laravel/actions/workflows/run-tests.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/geolocation-for-rust-laravel/run-tests.yml?branch=main&style=flat-square&label=tests" alt="Tests"></a>
  <a href="https://github.com/roundly-consulting/geolocation-for-rust-laravel/actions/workflows/lint.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/geolocation-for-rust-laravel/lint.yml?branch=main&style=flat-square&label=lint" alt="Lint"></a>
  <a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/donate-support%20our%20open%20source-F24E29?style=flat-square&logo=stripe&logoColor=white" alt="Donate"></a>
  <a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/patreon-become%20a%20patron-F96854?style=flat-square&logo=patreon&logoColor=white" alt="Patreon"></a>
  <a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=geolocation-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=flat-square&logo=bitcoin&logoColor=white" alt="Crypto"></a>
</p>
<!-- roundly-badges:end -->

# Geolocation for Rust Laravel

IP, address and reverse lookups for Laravel Rust through a fallback pipeline of providers (a local
MaxMind database, MaxMind's web service, IP2Location, IPinfo, Google and a configured default),
travel distances and distance matrices from Google's Routes API, a lookup cache, and spherical
geometry: distances, bearings, bounding boxes, polygons and a radius filter for your models.

## Installation

Requires Rust 1.99 and Laravel Rust 0.2.

```bash
cargo add geolocation-for-rust-laravel
cargo add http-client-rate-limits-for-rust-laravel   # its provider paces the HTTP providers
cargo add package-toolkit-for-rust-laravel   # only for async_trait on your own provider
cargo add enums-for-rust-laravel   # only for the Helpers trait (label())
```

The crate's `sqlite`, `postgres` and `mysql` features are for its standalone builds, tests and
docs.rs only: your app's own `laravel-rust` driver feature (`database-postgres`, `database-mysql` or
`database-sqlite`) completes the build.

## Usage

Register the provider next to the rate limits the HTTP providers pace their requests with, then
locate:

```rust
use geolocation_for_rust_laravel::{Coordinates, DistanceType, GeolocationServiceProvider, geolocation};
use http_client_rate_limits_for_rust_laravel::HttpClientRateLimitsServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(HttpClientRateLimitsServiceProvider);
    providers.add(GeolocationServiceProvider);
});

// Anywhere in a request, job or command: the first provider that knows the IP answers.
let api = geolocation().await?;
if let Some(location) = api.locate_ip("8.8.8.8").await? {
    println!("{} ({}, {})", location.human_readable, location.latitude, location.longitude);
}

// Geometry needs no provider at all.
let bratislava = Coordinates::new(48.1486, 17.1077)?;
let vienna = Coordinates::new(48.2082, 16.3738)?;
let meters = bratislava.distance_to(&vienna); // ≈ 54 818

// A travel distance from Google, with an API key from GOOGLE_MAPS_API_KEY.
let drive = api.distance_between(bratislava, vienna, DistanceType::Driving).await?;
```

Tests swap in the fake, which answers from seeded locations and records every call:

```rust
let fake = GeolocationFake::install(&app);
// … run the code under test …
fake.assert_located("8.8.8.8");
```

<!-- roundly-docs:start -->
## Documentation

The full documentation (configuration, every feature and its API, and testing) lives on our
website: **[roundly-consulting.com/open-source/docs/geolocation-for-rust-laravel](https://roundly-consulting.com/open-source/docs/geolocation-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=geolocation-for-rust-laravel)**

Release notes are in [CHANGELOG.md](CHANGELOG.md). To contribute, see the
[contributing guide](https://github.com/roundly-consulting/.github/blob/main/CONTRIBUTING.md).
<!-- roundly-docs:end -->

<!-- roundly-support:start -->
## Support our work

This crate is free and open source, built and maintained by
[Roundly Consulting](https://roundly-consulting.com/open-source?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=geolocation-for-rust-laravel).
If it saves you time, please consider supporting our open-source work — a one-time donation, a
monthly pledge on Patreon or a crypto donation helps fund maintenance, new features and new
packages.

<a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/Donate-Support%20Roundly%20open%20source-F24E29?style=for-the-badge&logo=stripe&logoColor=white" alt="Donate to Roundly open source"></a>
<a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/Patreon-Become%20a%20patron-F96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Become a patron on Patreon"></a>
<a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=geolocation-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/Crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=for-the-badge&logo=bitcoin&logoColor=white" alt="Donate crypto: BTC, ETH, BNB or SOL"></a>
<!-- roundly-support:end -->

## License

The MIT License (MIT). See [LICENSE.md](LICENSE.md).
