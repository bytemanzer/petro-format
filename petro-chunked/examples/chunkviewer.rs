use std::fmt;
use std::path::PathBuf;
use std::process::exit;

use clap::Parser;
use petro_chunked::chunk::{Chunk, ChunkContentKind};
use petro_chunked::cursor::Cursor;
use petro_chunked::error::ChunkError;
use petro_chunked::minichunk::MiniChunk;

#[derive(Parser)]
struct Args {
    /// The ALO file to parse.
    file: PathBuf,
}

fn main() {
    tracing_subscriber::fmt::init();
    let args = Args::parse();
    let content = match std::fs::read(&args.file) {
        Ok(content) => content,
        Err(err) => {
            eprintln!("{err:#}");
            exit(1);
        }
    };
    let mut cursor = Cursor::full_file(&content);
    let res = cursor.take_with_ctx(
        format!("while reading file {}", args.file.display()),
        |cursor| print_chunked(cursor, Indent::new(0)),
    );
    if let Err(err) = res {
        eprintln!("{err:#}");
        exit(1);
    }
}

/// Interpret the cursor as a series of chunks and print them.
fn print_chunked(cursor: &mut Cursor, indent: Indent) -> Result<(), ChunkError> {
    while !cursor.is_empty() {
        let chunk: Chunk = cursor.take()?;
        println!(
            "{indent}Found chunk with ID 0x{:0>8x} at offset {}",
            chunk.id(),
            chunk.pos()
        );
        chunk.decode_with(|kind, cursor| match kind {
            ChunkContentKind::Data => print_data_or_mini(cursor, indent.bump()),
            ChunkContentKind::Chunks => print_chunked(cursor, indent.bump()),
        })?;
    }
    Ok(())
}

fn print_data_or_mini(cursor: &mut Cursor, indent: Indent) -> Result<(), ChunkError> {
    match cursor.take::<Vec<MiniChunk>>() {
        Ok(mini_chunks) => {
            for chunk in mini_chunks {
                println!(
                    "{indent}Mini-Chunk ID 0x{:0>2x} at offset {}",
                    chunk.id(),
                    chunk.pos()
                );
                chunk.decode_with(|cursor| Ok(print_data(cursor.take_all(), indent.bump())))?;
            }
            Ok(())
        }
        // If the whole chunk isn't valid mini-chunks, print it as raw data instead.
        Err(_) => Ok(print_data(cursor.take_all(), indent)),
    }
}

fn print_data(data: &[u8], indent: Indent) {
    const MAX_WIDTH: usize = 20;
    print!("{indent}[");
    for (i, &b) in data[..data.len().min(MAX_WIDTH)].iter().enumerate() {
        if i != 0 {
            print!(" ");
        }
        print!("{b:0>2x}");
    }
    if data.len() > MAX_WIDTH {
        print!(" ...");
    }
    println!("]");
}

#[derive(Copy, Clone, Debug)]
struct Indent {
    depth: usize,
}

impl Indent {
    fn new(depth: usize) -> Self {
        Self { depth }
    }

    fn bump(&self) -> Indent {
        Indent {
            depth: self.depth + 4,
        }
    }
}

impl fmt::Display for Indent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const SPACE: &'static str = "                    ";
        for idx in (0..self.depth).step_by(SPACE.len()) {
            let n = (self.depth - idx).min(SPACE.len());
            f.write_str(&SPACE[..n])?;
        }
        Ok(())
    }
}
