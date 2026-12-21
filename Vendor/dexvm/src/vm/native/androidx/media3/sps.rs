//! Annex B sequence headers only. Never read a second NAL to finish a truncated SPS.
struct Bits<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn take(&mut self, n: usize) -> Option<u32> {
        let mut value = 0;
        for _ in 0..n {
            value =
                (value << 1) | u32::from((self.bytes.get(self.pos / 8)? >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        Some(value)
    }

    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.take(1)? == 0 {
            zeros += 1;
            if zeros > 30 {
                return None;
            }
        }
        Some((1 << zeros) - 1 + self.take(zeros)?)
    }

    fn dimensions(&mut self, w: u32, h: u32, chroma: u32, fields: u32) -> Option<(i32, i32)> {
        let (mut width, mut height) = (w, h);
        if self.take(1)? != 0 {
            let x = if matches!(chroma, 1 | 2) { 2 } else { 1 };
            let y = if chroma == 1 { 2 } else { 1 };
            width = width.checked_sub((self.ue()? + self.ue()?).checked_mul(x)?)?;
            height = height.checked_sub((self.ue()? + self.ue()?).checked_mul(y * fields)?)?;
        }
        ((1..=65535).contains(&width) && (1..=65535).contains(&height))
            .then_some((width as i32, height as i32))
    }

    fn chroma(&mut self) -> Option<u32> {
        match self.ue()? {
            3 if self.take(1)? != 0 => Some(0),
            c @ 0..=3 => Some(c),
            _ => None,
        }
    }

    fn avc(&mut self) -> Option<(i32, i32)> {
        let profile = self.take(8)?;
        self.take(16)?;
        if self.ue()? > 31 {
            return None;
        }
        let mut chroma = 1;
        if matches!(
            profile,
            100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
        ) {
            chroma = self.chroma()?;
            self.ue()?;
            self.ue()?;
            self.take(1)?;
            if self.take(1)? != 0 {
                for i in 0..if chroma == 3 { 12 } else { 8 } {
                    if self.take(1)? == 0 {
                        continue;
                    }
                    let mut scale = 8;
                    for _ in 0..if i < 6 { 16 } else { 64 } {
                        let code = self.ue()? as i32;
                        let delta = if code % 2 == 0 {
                            -code / 2
                        } else {
                            code / 2 + 1
                        };
                        scale = (scale + delta) & 255;
                        if scale == 0 {
                            break;
                        }
                    }
                }
            }
        }
        self.ue()?;
        match self.ue()? {
            0 => {
                self.ue()?;
            }
            1 => {
                self.take(1)?;
                self.ue()?;
                self.ue()?;
                let count = self.ue()?;
                if count > 255 {
                    return None;
                }
                for _ in 0..count {
                    self.ue()?;
                }
            }
            2 => (),
            _ => return None,
        }
        self.ue()?;
        self.take(1)?;
        let w = (self.ue()? + 1).checked_mul(16)?;
        let rows = self.ue()? + 1;
        let fields = 2 - self.take(1)?;
        if fields == 2 {
            self.take(1)?;
        }
        self.take(1)?;
        self.dimensions(w, rows.checked_mul(16 * fields)?, chroma, fields)
    }

    fn hevc(&mut self) -> Option<(i32, i32)> {
        self.take(4)?;
        let layers = self.take(3)?;
        if layers > 6 {
            return None;
        }
        self.take(1)?;
        // general_profile_tier_level, followed by optional sublayer profiles.
        self.pos += 96;
        if layers > 0 {
            let flags = self.take(16)?;
            for i in 0..layers {
                if flags & (0x8000 >> (2 * i)) != 0 {
                    self.pos += 88;
                }
                if flags & (0x4000 >> (2 * i)) != 0 {
                    self.pos += 8;
                }
            }
        }
        if self.ue()? > 15 {
            return None;
        }
        let chroma = self.chroma()?;
        let w = self.ue()?;
        let h = self.ue()?;
        self.dimensions(w, h, chroma, 1)
    }
}

pub(super) fn dimensions(stream: &[u8]) -> Option<(i32, i32)> {
    let mut starts = stream
        .windows(3)
        .enumerate()
        .filter(|(_, w)| *w == [0, 0, 1])
        .map(|(i, _)| i)
        .peekable();
    while let Some(i) = starts.next() {
        let nal = &stream[i + 3..starts.peek().copied().unwrap_or(stream.len())];
        let (hevc, data) = match nal {
            [0x42, second, rest @ ..] if second & 7 != 0 => (true, rest),
            [0x27 | 0x47 | 0x67, rest @ ..] => (false, rest),
            _ => continue,
        };
        let mut rbsp = Vec::with_capacity(data.len().min(4096));
        let mut zeros = 0;
        for &b in data.iter().take(4096) {
            if zeros == 2 && b == 3 {
                zeros = 0;
                continue;
            }
            rbsp.push(b);
            zeros = if b == 0 { zeros + 1 } else { 0 };
        }
        let mut bits = Bits {
            bytes: &rbsp,
            pos: 0,
        };
        let size = if hevc { bits.hevc() } else { bits.avc() };
        if size.is_some() {
            return size;
        }
    }
    None
}
