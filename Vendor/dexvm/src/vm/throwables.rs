use super::*;

impl Vm {
    // ---- throwables ----

    /// Real host directory backing `Context.getCacheDir()`: a fresh
    /// `<tmp>/dexvm-cache-<pid>-<n>` created on first use, so extension
    /// cache logic runs against a genuine filesystem.
    pub fn cache_root_path(&mut self) -> &str {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        if self.cache_root.is_none() {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("dexvm-cache-{}-{n}", std::process::id()));
            self.cache_root = Some(dir.to_string_lossy().into_owned());
        }
        self.cache_root.as_deref().unwrap_or("")
    }

    pub fn throwable_of(&mut self, class_desc: &str, message: impl Into<String>) -> u32 {
        let class = self.ensure_class_by_desc(class_desc).unwrap_or(0);
        self.alloc_with_payload(
            class,
            Some(Native::Throwable {
                trace: self.guest_trace(),
                message: Some(message.into()),
                cause: JValue::Null,
            }),
        )
    }

    pub fn err_npe(&mut self) -> u32 {
        if self.trace_enabled {
            eprintln!("NPE@created");
        }
        self.throwable_of("Ljava/lang/NullPointerException;", "")
    }
    pub fn err_npe_msg(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/NullPointerException;", msg)
    }
    pub fn err_arithmetic(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/ArithmeticException;", msg)
    }
    pub fn err_aioobe(&mut self, idx: i32, len: i32) -> u32 {
        self.throwable_of(
            "Ljava/lang/ArrayIndexOutOfBoundsException;",
            format!("Index {idx} out of bounds for length {len}"),
        )
    }
    pub fn err_ioobe(&mut self, idx: i32) -> u32 {
        self.throwable_of(
            "Ljava/lang/IndexOutOfBoundsException;",
            format!("Index {idx}"),
        )
    }
    pub fn err_cce(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/ClassCastException;", msg)
    }
    pub fn err_neg_arr_size(&mut self) -> u32 {
        self.throwable_of("Ljava/lang/NegativeArraySizeException;", "")
    }
    pub fn err_uoe(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/UnsupportedOperationException;", msg)
    }
    pub fn err_iae(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/IllegalArgumentException;", msg)
    }
    pub fn err_ise(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/IllegalStateException;", msg)
    }
    pub fn err_nfe(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/NumberFormatException;", msg)
    }
    pub fn err_fnf(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/io/FileNotFoundException;", msg)
    }
    pub fn err_ioe(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/io/IOException;", msg)
    }
    pub fn err_sioobe(&mut self, msg: impl Into<String>) -> u32 {
        self.throwable_of("Ljava/lang/StringIndexOutOfBoundsException;", msg)
    }
}
