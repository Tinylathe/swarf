//! Which kind of file an extension belongs to.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Kind {
    Video,
    Pictures,
    Audio,
    Documents,
    Archives,
    Programs,
    Other,
}

pub const KINDS: [Kind; 7] =
    [Kind::Video, Kind::Pictures, Kind::Audio, Kind::Documents, Kind::Archives, Kind::Programs, Kind::Other];

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Video => "Video",
            Kind::Pictures => "Pictures",
            Kind::Audio => "Audio",
            Kind::Documents => "Documents",
            Kind::Archives => "Archives and installers",
            Kind::Programs => "Programs and system",
            Kind::Other => "Everything else",
        }
    }

    /// `ext` is lower case and has no dot.
    pub fn of(ext: &str) -> Kind {
        match ext {
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "flv" | "m4v" | "mpg" | "mpeg" | "ts" | "m2ts" | "mts"
            | "vob" | "3gp" | "ogv" | "mxf" | "divx" | "asf" | "prores" | "braw" => Kind::Video,
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic" | "heif" | "avif" | "svg"
            | "ico" | "psd" | "psb" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" | "raf" | "ai"
            | "eps" | "xcf" | "kra" | "clip" | "jxl" | "jfif" | "tga" | "exr" | "hdr" | "dds" | "blend" => Kind::Pictures,
            "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "oga" | "opus" | "wma" | "aiff" | "aif" | "mid" | "midi"
            | "ape" | "alac" | "amr" | "m4b" | "flp" | "als" | "sf2" => Kind::Audio,
            "pdf" | "doc" | "docx" | "docm" | "dot" | "dotx" | "xls" | "xlsx" | "xlsm" | "xlsb" | "csv" | "ppt"
            | "pptx" | "pptm" | "pps" | "ppsx" | "odt" | "ods" | "odp" | "rtf" | "txt" | "md" | "epub" | "mobi"
            | "azw" | "azw3" | "djvu" | "xps" | "tex" | "pst" | "ost" | "eml" | "msg" | "one" | "accdb" | "mdb"
            | "htm" | "html" | "log" => Kind::Documents,
            "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "lz4" | "cab" | "iso" | "img"
            | "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "msp" | "msu" | "wim" | "esd" | "swm" | "vhd"
            | "vhdx" | "vmdk" | "vdi" | "qcow2" | "ova" | "dmg" | "apk" | "xapk" | "aab" | "ipa" | "jar" | "whl"
            | "nupkg" | "deb" | "rpm" | "bak" | "gho" | "tib" => Kind::Archives,
            "exe" | "dll" | "sys" | "drv" | "ocx" | "scr" | "cpl" | "mui" | "cat" | "inf" | "pdb" | "lib" | "obj"
            | "o" | "a" | "so" | "node" | "pyd" | "pyc" | "rlib" | "rmeta" | "winmd" | "efi" | "com" | "bat"
            | "cmd" | "ps1" | "manifest" | "ttf" | "otf" | "ttc" | "fon" | "etl" | "evtx" | "dmp" | "pf" | "mum"
            | "pnf" | "nls" | "tlb" | "aux" | "asar" | "pak" => Kind::Programs,
            _ => Kind::Other,
        }
    }
}

/// The extension of a file name: lower case, no dot. Empty when there is none or it is not a real one.
pub fn extension(name: &[u8]) -> String {
    let Some(dot) = name.iter().rposition(|&b| b == b'.') else { return String::new() };
    let ext = &name[dot + 1..];
    if dot == 0 || ext.is_empty() || ext.len() > 12 || !ext.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') {
        return String::new();
    }
    ext.iter().map(|b| b.to_ascii_lowercase() as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions() {
        assert_eq!(extension(b"Film.MP4"), "mp4");
        assert_eq!(extension(b"archive.tar.gz"), "gz");
        assert_eq!(extension(b".gitignore"), "");
        assert_eq!(extension(b"noext"), "");
        assert_eq!(extension(b"ends."), "");
        assert_eq!(extension(b"Mr. Smith's letter"), "");
        assert_eq!(extension("photo.é".as_bytes()), "");
    }

    #[test]
    fn kinds() {
        assert_eq!(Kind::of("mkv"), Kind::Video);
        assert_eq!(Kind::of("dll"), Kind::Programs);
        assert_eq!(Kind::of("iso"), Kind::Archives);
        assert_eq!(Kind::of(""), Kind::Other);
        assert_eq!(KINDS.len(), Kind::Other as usize + 1);
    }
}
