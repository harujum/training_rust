#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputFormat {
    Jpeg,
    Png,
    Webp,
    Avif,
    Jxl,
}

impl OutputFormat {
    pub const fn supports_lossless(self) -> bool {
        matches!(self, Self::Png | Self::Webp | Self::Avif | Self::Jxl)
    }

    pub const fn supports_lossy(self) -> bool {
        matches!(self, Self::Jpeg | Self::Webp | Self::Avif | Self::Jxl)
    }
}

#[cfg(test)]
mod tests {
    use super::OutputFormat;

    #[test]
    fn output_modes_match_design_table() {
        assert!(!OutputFormat::Jpeg.supports_lossless());
        assert!(OutputFormat::Jpeg.supports_lossy());
        assert!(OutputFormat::Png.supports_lossless());
        assert!(!OutputFormat::Png.supports_lossy());
        for format in [OutputFormat::Webp, OutputFormat::Avif, OutputFormat::Jxl] {
            assert!(format.supports_lossless());
            assert!(format.supports_lossy());
        }
    }
}
