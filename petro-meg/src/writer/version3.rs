use std::io::{self, Read, Write};

use byteorder::{LE, WriteBytesExt as _};

use crate::crypto::Key;
use crate::crypto::writer::{
    round_up_to_block, with_encrypting_writer, with_encrypting_writer_capacity,
};
use crate::version::MegV3;
use crate::writer::{BuildMeg, MegBuilder, WriteEncrypted, WriteVersion, write_names};
use crate::{ID2, V3_FILE_RECORD_CONTENT_LEN};

impl BuildMeg for MegV3 {
    type Settings = V3Settings;

    fn builder<F>(self) -> MegBuilder<F, Self::Settings> {
        MegBuilder::new(Default::default())
    }
}

/// Stores version-specific settings for V3 MEGA files.
///
/// You should generally not need to interact with this type directly. When you create a
/// [`MegBuilder`] with [`MegV3::builder`], it will have the type `MegBuilder<F, V3Settings>`. All
/// relevant functionality related to the version-specific settings is exposed as inherent methods
/// on `MegBuilder`.
///
/// `V3Settings`, enables the [`MegBuilder::set_encryption`] method.

#[derive(Default)]
pub struct V3Settings {
    encryption: Option<Key>,
}

impl WriteEncrypted for V3Settings {
    fn encryption(&self) -> Option<&Key> {
        self.encryption.as_ref()
    }

    fn set_encryption(&mut self, encryption: Option<Key>) {
        self.encryption = encryption;
    }
}

impl WriteVersion for V3Settings {
    fn file_limit(&self) -> u32 {
        // For V3 the file limit is lowered to u16 because the name index field has been shortened.
        u16::MAX as u32
    }

    fn header_size(&self) -> u32 {
        6 * size_of::<u32>() as u32
    }

    fn adjust_len(&self, len: u32) -> Option<u32> {
        if self.encryption.is_none() {
            Some(len)
        } else {
            round_up_to_block(len as u64).try_into().ok()
        }
    }

    fn file_record_size(&self) -> u32 {
        let flags_len = size_of::<u16>() as u32;
        let content_len = V3_FILE_RECORD_CONTENT_LEN as u32;
        if self.encryption.is_some() {
            flags_len + round_up_to_block(content_len as u64) as u32
        } else {
            flags_len + content_len
        }
    }

    fn write_header<W: Write>(
        &self,
        writer: &mut W,
        num_files: u32,
        data_offset: u32,
        names_len: u32,
    ) -> io::Result<()> {
        let flags = match self.encryption {
            Some(_) => 0x8FFF_FFFF,
            None => u32::MAX,
        };

        writer.write_u32::<LE>(flags)?;
        writer.write_u32::<LE>(ID2)?;
        writer.write_u32::<LE>(data_offset)?;
        // Num files and num names are always the same.
        writer.write_u32::<LE>(num_files)?;
        writer.write_u32::<LE>(num_files)?;
        // Use the calculated names section length.
        writer.write_u32::<LE>(names_len)?;
        Ok(())
    }

    fn write_names<'p, W, I>(&self, writer: &mut W, names: I) -> io::Result<()>
    where
        W: Write,
        I: IntoIterator<Item = &'p crate::path::MegPath>,
    {
        match self.encryption {
            Some(ref key) => with_encrypting_writer(writer, key, |w| write_names(w, names)),
            None => write_names(writer, names),
        }
    }

    fn write_file_record<W: Write>(
        &self,
        writer: &mut W,
        crc: u32,
        index: u32,
        start: u32,
        size: u32,
    ) -> io::Result<()> {
        match self.encryption {
            Some(ref key) => {
                // Write the flags field directly.
                writer.write_u16::<LE>(1)?;
                with_encrypting_writer_capacity(writer, key, V3_FILE_RECORD_CONTENT_LEN, |w| {
                    write_v3_file_record(w, crc, index, start, size)
                })
            }
            None => {
                // Write the flags field directly.
                writer.write_u16::<LE>(0)?;
                write_v3_file_record(writer, crc, index, start, size)
            }
        }
    }

    fn write_file<W: Write, R: Read>(&self, writer: &mut W, mut file: R) -> io::Result<u64> {
        match self.encryption {
            Some(ref key) => with_encrypting_writer(writer, key, |w| io::copy(&mut file, w)),
            None => io::copy(&mut file, writer),
        }
    }
}

fn write_v3_file_record<W: Write>(
    writer: &mut W,
    crc: u32,
    index: u32,
    start: u32,
    size: u32,
) -> io::Result<()> {
    writer.write_u32::<LE>(crc)?;
    writer.write_u32::<LE>(index)?;
    // In the record format, size actually comes before start.
    writer.write_u32::<LE>(size)?;
    writer.write_u32::<LE>(start)?;
    // Write the index again as the name value. This should already have been validated.
    writer.write_u16::<LE>(index as u16)?;
    Ok(())
}

#[cfg(all(test, feature = "reader"))]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::path::meg_path;
    use crate::reader::{MegReadOptions, ReadMegMeta as _};

    #[test]
    fn encrypted_v3_roundtrip() {
        let key = Key::new(
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
            [16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1],
        );

        let mut builder = MegV3.builder::<&[u8]>();
        builder.set_encryption(Some(key.clone()));
        builder.insert(meg_path!("SOME\\PATH\\FIRST.TXT").to_owned(), b"First file payload");
        builder.insert(
            meg_path!("OTHER\\DIR\\SECOND.TXT").to_owned(),
            b"Exact 32 bytes of V3 test data!!",
        );

        let mut archive = Vec::new();
        builder.build(&mut archive).unwrap();

        let mut opts = MegReadOptions::new();
        opts.set_key(Some(key));
        let entries = MegV3.read_meg_meta_opt(archive.as_slice(), &opts).unwrap();
        assert_eq!(entries.len(), 2);

        let mut cursor = Cursor::new(archive.as_slice());
        let mut extracted = Vec::new();
        for entry in &entries {
            assert!(entry.encrypted());
            let mut body = Vec::new();
            entry.extract_from(&mut cursor, &opts).unwrap().read_to_end(&mut body).unwrap();
            extracted.push((entry.name().as_str(), body));
        }

        assert!(extracted.contains(&("SOME\\PATH\\FIRST.TXT", b"First file payload".to_vec())));
        assert!(
            extracted.contains(&(
                "OTHER\\DIR\\SECOND.TXT",
                b"Exact 32 bytes of V3 test data!!".to_vec()
            ))
        );
    }
}
