//! This is an umbrella crate which combines a few Petroglyph format parser crates into one.
//!
//! Note that this crate actually *mostly* exists to reserve the repository name as a crate name;
//! most users will likely prefer to import the crates individually (e.g. use `petro_alo` instead
//! of `petro_format::alo`). However if you do prefer the combined-crate format, you are of course
//! free to use `petro-format`.
//!
//! Each sub-crate has its own feature:
//!
//! | Crate                                                     | Feature   | Default |
//! | :-------------------------------------------------------- | :-------- | :-----: |
//! | [`petro-alo`](https://crates.io/crates/petro-alo)         | `alo`     | Yes     |
//! | [`petro-chunked`](https://crates.io/crates/petro-chunked) | `chunked` | No      |
//! | [`petro-meg`](https://crates.io/crates/petro-meg)         | `meg`     | Yes     |
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "alo")]
#[doc(inline)]
pub use petro_alo as alo;

#[cfg(feature = "chunked")]
#[doc(inline)]
pub use petro_chunked as chunked;

#[cfg(feature = "meg")]
#[doc(inline)]
pub use petro_meg as meg;
