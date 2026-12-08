//! Provides common context messages for chunk decoding.

#[doc(inline)]
pub use describe_type::*;
#[doc(inline)]
pub use fragment::*;
#[doc(inline)]
pub use invalid_chunk_structure::*;
#[doc(inline)]
pub use invalid_values::*;
#[doc(inline)]
pub use while_decoding::*;
#[doc(inline)]
pub use wrong_data_len::*;

mod describe_type;
mod fragment;
mod invalid_chunk_structure;
mod invalid_values;
mod while_decoding;
mod wrong_data_len;

/// Creates an error message for an expectation of one of several possible things. It is formatted
/// as `"one of A, B, C, or D"`.
///
/// If passed a single message, returns it unchanged. If passed more than one message, produces a
/// String formatted from the concatenation of the messages.
///
/// We don't bother with a complex structural type, because by the time you're sending multiple
/// messages of different types, it probably makes more sense to just turn it into a string eagerly
/// rather than making a big pile of `Box<dyn Message>`es.
#[macro_export]
macro_rules! one_of {
    ($message:expr $(,)?) => {
        $message
    };
    // special case for two elements to skip the comma.
    ($first:expr, $second:expr $(,)?) => {
        format!("either {} or {}", $first, $second)
    };
    ($first:expr, $($rest:expr),+ $(,)?) => {
        format!(
            $crate::one_of!(@formatstr ["one of {}",], [$($rest,)+]),
            $first, $($rest,)+
        )
    };
    (@formatstr [$($acc:literal,)+], []) => {
        concat!($($acc,)+)
    };
    (@formatstr [$($acc:literal,)+], [$first:expr,]) => {
        $crate::one_of!(@formatstr [$($acc,)+ ", or {}",], [])
    };
    (@formatstr [$($acc:literal,)+], [$first:expr, $($rest:expr,)+]) => {
        $crate::one_of!(@formatstr [$($acc,)+ ", {}",], [$($rest,)+])
    };
}
