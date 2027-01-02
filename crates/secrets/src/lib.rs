pub mod crypto;
mod escapes;
pub mod keystore;
pub mod mask;
mod model;
pub mod patterns;
pub mod redact;
mod service;
mod store;
use devbox_protocol::{Exporter, method};
pub use model::*;
pub use service::SecretsService;
pub use store::{MIGRATIONS, sealed_revision};
method!(pub Status = "secrets.status", query, Empty => PublicKeyStatus, SecretsError);
method!(pub Reset = "secrets.reset", mutation(always), Empty => devbox_protocol::Done, SecretsError);
method!(pub List = "secrets.list", query, Empty => Vec<SecretInfo>, SecretsError);
method!(pub Set = "secrets.set", mutation, SetSecret => devbox_protocol::Done, SecretsError);
method!(pub Delete = "secrets.delete", mutation(always), Name => devbox_protocol::Done, SecretsError);
method!(pub ExportKey = "secrets.export_key", query, Empty => Recovery, SecretsError);
method!(pub ImportKey = "secrets.import_key", mutation, Recovery => devbox_protocol::Done, SecretsError);
method!(pub SecretsMask = "secrets.mask", query, MaskText => MaskedText, SecretsError);
pub fn export<X: Exporter>(x: &mut X) {
    x.method::<Status>();
    x.method::<Reset>();
    x.method::<List>();
    x.method::<Set>();
    x.method::<Delete>();
    x.method::<ExportKey>();
    x.method::<ImportKey>();
    x.method::<SecretsMask>();
}
pub type R<T> = Result<T, devbox_protocol::Fail<SecretsError>>;
#[cfg(test)]
mod crypto_tests;
#[cfg(test)]
mod mask_tests;
#[cfg(test)]
mod store_tests;

#[cfg(test)]
mod initialization_tests;
#[cfg(test)]
mod keystore_tests;
