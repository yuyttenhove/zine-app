//! Profile-driven export conversion. Editable document colors are interpreted as
//! sRGB; destination ink separation is performed by Little CMS, never a formula.
use crate::model::{PrintColorMode, PrintSettings};
use lcms2::{
    ColorSpaceSignature, Flags, Intent, PixelFormat, Profile, ProfileClassSignature, Transform,
};

pub struct BuiltinProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub bytes: &'static [u8],
}
// Only profiles with an explicit redistribution license may be added here.
pub const BUILTIN_PROFILES: &[BuiltinProfile] = &[
    BuiltinProfile {
        id: "fogra51",
        name: "Premium coated · FOGRA51",
        description: "Coated stock, FOGRA51 reference condition. Confirm with your printer.",
        bytes: include_bytes!("../assets/profiles/fogra51.icc"),
    },
    BuiltinProfile {
        id: "fogra52",
        name: "Uncoated · FOGRA52",
        description: "Uncoated stock, FOGRA52 reference condition. Confirm with your printer.",
        bytes: include_bytes!("../assets/profiles/fogra52.icc"),
    },
    BuiltinProfile {
        id: "fogra39",
        name: "Coated · FOGRA39",
        description: "Legacy coated stock, FOGRA39 reference condition. Confirm with your printer.",
        bytes: include_bytes!("../assets/profiles/fogra39.icc"),
    },
];

pub fn selected_profile(settings: &PrintSettings) -> Result<(String, Vec<u8>), String> {
    if settings.profile == "custom" {
        let profile = settings
            .custom_profile
            .as_ref()
            .ok_or("Choose a CMYK output profile before exporting.")?;
        validate_cmyk_profile(&profile.bytes)?;
        Ok((profile.name.clone(), profile.bytes.clone()))
    } else {
        let profile = BUILTIN_PROFILES
            .iter()
            .find(|profile| profile.id == settings.profile)
            .ok_or_else(|| {
                format!(
                    "CMYK output profile '{}' is unavailable. Import a printer profile.",
                    settings.profile
                )
            })?;
        validate_cmyk_profile(profile.bytes)?;
        Ok((profile.name.into(), profile.bytes.to_vec()))
    }
}

fn cmyk_transform(bytes: &[u8]) -> Result<Transform<[u8; 3], [u8; 4]>, String> {
    if bytes.len() < 128 || bytes.len() > 64 * 1024 * 1024 {
        return Err("The ICC profile is empty, truncated, or larger than 64 MB.".into());
    }
    let profile =
        Profile::new_icc(bytes).map_err(|error| format!("Cannot read ICC profile: {error}"))?;
    if profile.color_space() != ColorSpaceSignature::CmykData
        || profile.device_class() != ProfileClassSignature::OutputClass
    {
        return Err("Choose a CMYK printer/output ICC profile; RGB, scanner and device-link profiles are unsupported.".into());
    }
    Transform::new_flags(
        &Profile::new_srgb(),
        PixelFormat::RGB_8,
        &profile,
        PixelFormat::CMYK_8,
        Intent::RelativeColorimetric,
        Flags::BLACKPOINT_COMPENSATION,
    )
    .map_err(|error| format!("The ICC profile cannot convert sRGB to CMYK: {error}"))
}

pub fn validate_cmyk_profile(bytes: &[u8]) -> Result<(), String> {
    cmyk_transform(bytes).map(|_| ())
}

pub struct ColorPipeline {
    pub profile_name: Option<String>,
    pub profile_bytes: Option<Vec<u8>>,
    transform: Option<Transform<[u8; 3], [u8; 4]>>,
}
impl ColorPipeline {
    pub fn new(settings: &PrintSettings) -> Result<Self, String> {
        if settings.mode == PrintColorMode::Rgb {
            return Ok(Self {
                profile_name: None,
                profile_bytes: None,
                transform: None,
            });
        }
        let (name, bytes) = selected_profile(settings)?;
        let transform = cmyk_transform(&bytes)?;
        Ok(Self {
            profile_name: Some(name),
            profile_bytes: Some(bytes),
            transform: Some(transform),
        })
    }
    pub fn is_cmyk(&self) -> bool {
        self.transform.is_some()
    }
    pub fn color(&self, rgb: [u8; 3]) -> Vec<f32> {
        self.pixels(&[rgb])
            .iter()
            .map(|value| *value as f32 / 255.)
            .collect()
    }
    pub fn pixels(&self, rgb: &[[u8; 3]]) -> Vec<u8> {
        if let Some(transform) = &self.transform {
            let mut result = Vec::with_capacity(rgb.len() * 4);
            // Bound the conversion scratch space and Little CMS's u32 pixel count.
            for chunk in rgb.chunks(16_384) {
                let mut cmyk = vec![[0u8; 4]; chunk.len()];
                transform.transform_pixels(chunk, &mut cmyk);
                result.extend(cmyk.into_iter().flatten());
            }
            result
        } else {
            rgb.iter().flatten().copied().collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_and_rgb_profiles() {
        assert!(validate_cmyk_profile(b"not a profile").is_err());
        assert!(validate_cmyk_profile(&Profile::new_srgb().icc().unwrap()).is_err());
    }
    #[test]
    fn bundled_profiles_are_real_cmyk_outputs_and_convert_rgb() {
        assert_eq!(BUILTIN_PROFILES.len(), 3);
        for profile in BUILTIN_PROFILES {
            validate_cmyk_profile(profile.bytes).unwrap();
            let settings = PrintSettings {
                mode: PrintColorMode::Cmyk,
                profile: profile.id.into(),
                custom_profile: None,
            };
            let pipeline = ColorPipeline::new(&settings).unwrap();
            let pixels = pipeline.pixels(&[[255, 255, 255], [0, 0, 0], [255, 0, 0]]);
            assert_eq!(pixels.len(), 12);
            assert!(
                pixels[..4].iter().all(|ink| *ink <= 3),
                "paper white uses no ink"
            );
            assert!(pixels[7] > 100, "black has substantial K");
            assert!(
                pixels[9] > 100 && pixels[10] > 100,
                "red has magenta/yellow ink"
            );
        }
    }
    #[test]
    fn custom_profile_selection_validates_and_preserves_embedded_bytes() {
        let bytes = BUILTIN_PROFILES[0].bytes.to_vec();
        let mut settings = PrintSettings {
            mode: PrintColorMode::Cmyk,
            profile: "custom".into(),
            custom_profile: Some(crate::model::IccProfile {
                name: "My printer".into(),
                bytes: bytes.clone(),
            }),
        };
        let pipeline = ColorPipeline::new(&settings).unwrap();
        assert_eq!(pipeline.profile_bytes.unwrap(), bytes);
        settings.custom_profile.as_mut().unwrap().bytes = Profile::new_srgb().icc().unwrap();
        assert!(ColorPipeline::new(&settings).is_err());
        settings.custom_profile = None;
        assert!(ColorPipeline::new(&settings).is_err());
    }
    #[test]
    fn review_rgb_does_not_require_a_printer_profile() {
        let mut settings = PrintSettings {
            profile: "missing".into(),
            ..PrintSettings::default()
        };
        assert_eq!(
            ColorPipeline::new(&settings).unwrap().pixels(&[[1, 2, 3]]),
            vec![1, 2, 3]
        );
        settings.mode = PrintColorMode::Cmyk;
        assert!(ColorPipeline::new(&settings).is_err());
    }
}
