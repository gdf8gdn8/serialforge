use serde::{
    Deserialize,
    Serialize,
};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinStep {
    pub dtr: Option<bool>,
    pub rts: Option<bool>,
    pub delay_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PinSequencePreset {
    #[default]
    Esp32Bootloader,
    Esp32Reset,
    ArduinoDtrReset,
    PulseRts,
    PulseDtr,
}

impl PinSequencePreset {
    pub const ALL: [Self; 5] = [
        Self::Esp32Bootloader,
        Self::Esp32Reset,
        Self::ArduinoDtrReset,
        Self::PulseRts,
        Self::PulseDtr,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Esp32Bootloader => "ESP32 Bootloader (EN + GPIO0)",
            Self::Esp32Reset => "ESP32 / ESP8266 Reset (RTS)",
            Self::ArduinoDtrReset => "Arduino DTR Reset",
            Self::PulseRts => "Pulse RTS",
            Self::PulseDtr => "Pulse DTR",
        }
    }

    #[must_use]
    pub fn description(self) -> &'static str {
        match self {
            Self::Esp32Bootloader => {
                "Asserts RTS (EN low), then asserts DTR (GPIO0 low) as RTS releases to enter ROM bootloader"
            }
            Self::Esp32Reset => "Pulses RTS (EN/RST) to reboot target into normal firmware",
            Self::ArduinoDtrReset => "Pulses DTR to trigger capacitor-coupled MCU reset",
            Self::PulseRts => "Asserts RTS for Hold ms, then releases",
            Self::PulseDtr => "Asserts DTR for Hold ms, then releases",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let normalized = name.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        match normalized.as_str() {
            "esp32_boot" | "esp32_bootloader" | "esp32_flash" | "bootloader" => {
                Some(Self::Esp32Bootloader)
            }
            "esp32_reset" | "esp8266_reset" | "reset" => Some(Self::Esp32Reset),
            "arduino" | "arduino_reset" | "arduino_dtr" | "arduino_dtr_reset" => {
                Some(Self::ArduinoDtrReset)
            }
            "pulse_rts" | "rts" => Some(Self::PulseRts),
            "pulse_dtr" | "dtr" => Some(Self::PulseDtr),
            _ => None,
        }
    }

    #[must_use]
    pub fn build_steps(self, hold_ms: u64, delay_ms: u64) -> Vec<PinStep> {
        match self {
            Self::Esp32Bootloader => vec![
                PinStep {
                    dtr: Some(false),
                    rts: Some(true),
                    delay_ms: hold_ms,
                },
                PinStep {
                    dtr: Some(true),
                    rts: Some(false),
                    delay_ms,
                },
                PinStep {
                    dtr: Some(false),
                    rts: Some(false),
                    delay_ms: 0,
                },
            ],
            Self::Esp32Reset => vec![
                PinStep {
                    dtr: Some(false),
                    rts: Some(true),
                    delay_ms: hold_ms,
                },
                PinStep {
                    dtr: Some(false),
                    rts: Some(false),
                    delay_ms,
                },
            ],
            Self::ArduinoDtrReset | Self::PulseDtr => vec![
                PinStep {
                    dtr: Some(true),
                    rts: None,
                    delay_ms: hold_ms,
                },
                PinStep {
                    dtr: Some(false),
                    rts: None,
                    delay_ms,
                },
            ],
            Self::PulseRts => vec![
                PinStep {
                    dtr: None,
                    rts: Some(true),
                    delay_ms: hold_ms,
                },
                PinStep {
                    dtr: None,
                    rts: Some(false),
                    delay_ms,
                },
            ],
        }
    }
}

impl fmt::Display for PinSequencePreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_esp32_bootloader_sequence_steps() {
        let steps = PinSequencePreset::Esp32Bootloader.build_steps(100, 50);
        assert_eq!(
            steps,
            vec![
                PinStep {
                    dtr: Some(false),
                    rts: Some(true),
                    delay_ms: 100
                },
                PinStep {
                    dtr: Some(true),
                    rts: Some(false),
                    delay_ms: 50
                },
                PinStep {
                    dtr: Some(false),
                    rts: Some(false),
                    delay_ms: 0
                },
            ]
        );
    }

    #[test]
    fn test_preset_name_parsing_aliases() {
        assert_eq!(
            PinSequencePreset::from_name("esp32_boot"),
            Some(PinSequencePreset::Esp32Bootloader)
        );
        assert_eq!(
            PinSequencePreset::from_name("ESP32-Reset"),
            Some(PinSequencePreset::Esp32Reset)
        );
        assert_eq!(
            PinSequencePreset::from_name("arduino reset"),
            Some(PinSequencePreset::ArduinoDtrReset)
        );
        assert_eq!(
            PinSequencePreset::from_name("pulse_rts"),
            Some(PinSequencePreset::PulseRts)
        );
        assert_eq!(
            PinSequencePreset::from_name("pulse_dtr"),
            Some(PinSequencePreset::PulseDtr)
        );
        assert_eq!(PinSequencePreset::from_name("unknown"), None);
    }
}
