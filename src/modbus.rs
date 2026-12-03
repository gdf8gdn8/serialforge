//! Modbus RTU utilities (CRC-16 calculation, frame builder, response decoder).

/// Calculate Modbus RTU CRC-16 (Polynomial 0xA001, initial value 0xFFFF).
/// Returns (crc_low, crc_high) as (u8, u8) according to little-endian Modbus standard,
/// or u16 as little-endian.
#[must_use]
pub fn modbus_crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            if (crc & 0x0001) != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

/// Appends Modbus RTU CRC-16 (low byte first, then high byte) to the payload.
#[must_use]
pub fn append_crc16(payload: &[u8]) -> Vec<u8> {
    let crc = modbus_crc16(payload);
    let mut frame = payload.to_vec();
    frame.push((crc & 0xFF) as u8);
    frame.push(((crc >> 8) & 0xFF) as u8);
    frame
}

/// Verifies whether the last 2 bytes match the CRC-16 of the preceding data.
#[must_use]
pub fn verify_crc16(frame: &[u8]) -> bool {
    if frame.len() < 3 {
        return false;
    }
    let data_len = frame.len() - 2;
    let expected_crc = modbus_crc16(&frame[..data_len]);
    let actual_crc = u16::from(frame[data_len]) | (u16::from(frame[data_len + 1]) << 8);
    expected_crc == actual_crc
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModbusFunction {
    ReadCoils = 0x01,
    ReadDiscreteInputs = 0x02,
    ReadHoldingRegisters = 0x03,
    ReadInputRegisters = 0x04,
    WriteSingleCoil = 0x05,
    WriteSingleRegister = 0x06,
    WriteMultipleCoils = 0x0F,
    WriteMultipleRegisters = 0x10,
}

impl ModbusFunction {
    #[must_use]
    pub fn code(&self) -> u8 {
        *self as u8
    }

    #[must_use]
    pub fn description(&self) -> &'static str {
        match self {
            Self::ReadCoils => "01: Read Coils",
            Self::ReadDiscreteInputs => "02: Read Discrete Inputs",
            Self::ReadHoldingRegisters => "03: Read Holding Registers",
            Self::ReadInputRegisters => "04: Read Input Registers",
            Self::WriteSingleCoil => "05: Write Single Coil",
            Self::WriteSingleRegister => "06: Write Single Register",
            Self::WriteMultipleCoils => "15 (0x0F): Write Multiple Coils",
            Self::WriteMultipleRegisters => "16 (0x10): Write Multiple Registers",
        }
    }
}

/// Builds standard Modbus RTU request frames with CRC16 appended.
pub fn build_modbus_frame(
    slave_id: u8,
    function: ModbusFunction,
    address: u16,
    value_or_count: u16,
) -> Vec<u8> {
    let mut p = Vec::with_capacity(8);
    p.push(slave_id);
    p.push(function.code());
    p.push(((address >> 8) & 0xFF) as u8);
    p.push((address & 0xFF) as u8);
    p.push(((value_or_count >> 8) & 0xFF) as u8);
    p.push((value_or_count & 0xFF) as u8);
    append_crc16(&p)
}

/// Decodes a Modbus RTU response frame into human-readable description.
#[must_use]
pub fn decode_modbus_response(frame: &[u8]) -> String {
    if frame.len() < 3 {
        return format!("Frame too short ({} bytes)", frame.len());
    }

    let slave = frame[0];
    let func = frame[1];
    let valid_crc = verify_crc16(frame);
    let crc_str = if valid_crc { "CRC OK" } else { "CRC ERROR!" };

    // Check if error / exception response (function code | 0x80)
    if func & 0x80 != 0 {
        let original_func = func & 0x7F;
        let exc_code = if frame.len() >= 3 { frame[2] } else { 0 };
        let exc_name = match exc_code {
            1 => "Illegal Function",
            2 => "Illegal Data Address",
            3 => "Illegal Data Value",
            4 => "Slave Device Failure",
            5 => "Acknowledge",
            6 => "Slave Device Busy",
            _ => "Unknown Exception",
        };
        return format!(
            "Modbus Exception: Slave={slave}, Func=0x{original_func:02X}, ExceptionCode={exc_code} ({exc_name}) [{crc_str}]"
        );
    }

    match func {
        0x01 | 0x02 => {
            // Read Coils / Discrete Inputs: [slave, func, byte_count, data bytes..., crc_lo, crc_hi]
            if frame.len() < 5 {
                return format!(
                    "Slave={slave}, Func=0x{func:02X}: Incomplete response [{crc_str}]"
                );
            }
            let byte_count = frame[2] as usize;
            let data_bytes = &frame[3..3 + byte_count.min(frame.len().saturating_sub(5))];
            let mut bits = Vec::new();
            for &b in data_bytes {
                for i in 0..8 {
                    bits.push(if (b >> i) & 1 == 1 { "1" } else { "0" });
                }
            }
            format!(
                "Slave={slave}, Read Coils/Inputs ({} bytes): [{}] [{crc_str}]",
                byte_count,
                bits.join(", ")
            )
        }
        0x03 | 0x04 => {
            // Read Holding / Input Registers: [slave, func, byte_count, hi, lo, ..., crc_lo, crc_hi]
            if frame.len() < 5 {
                return format!(
                    "Slave={slave}, Func=0x{func:02X}: Incomplete response [{crc_str}]"
                );
            }
            let byte_count = frame[2] as usize;
            let num_regs = byte_count / 2;
            let mut registers = Vec::new();
            let mut idx = 3;
            for _ in 0..num_regs {
                if idx + 1 < frame.len().saturating_sub(2) {
                    let reg = (u16::from(frame[idx]) << 8) | u16::from(frame[idx + 1]);
                    registers.push(format!("0x{reg:04X} ({reg})"));
                    idx += 2;
                }
            }
            format!(
                "Slave={slave}, Registers ({} reg(s)): [{}] [{crc_str}]",
                registers.len(),
                registers.join(", ")
            )
        }
        0x05 => {
            // Write Single Coil response mirrors request: [slave, 05, addr_hi, addr_lo, val_hi, val_lo, crc, crc]
            if frame.len() >= 8 {
                let addr = (u16::from(frame[2]) << 8) | u16::from(frame[3]);
                let val = (u16::from(frame[4]) << 8) | u16::from(frame[5]);
                let state = if val == 0xFF00 { "ON" } else { "OFF" };
                format!(
                    "Slave={slave}, Write Single Coil at Addr={addr}: {state} (0x{val:04X}) [{crc_str}]"
                )
            } else {
                format!("Slave={slave}, Write Single Coil response [{crc_str}]")
            }
        }
        0x06 => {
            // Write Single Register response mirrors request
            if frame.len() >= 8 {
                let addr = (u16::from(frame[2]) << 8) | u16::from(frame[3]);
                let val = (u16::from(frame[4]) << 8) | u16::from(frame[5]);
                format!(
                    "Slave={slave}, Write Single Register at Addr={addr}: Value=0x{val:04X} ({val}) [{crc_str}]"
                )
            } else {
                format!("Slave={slave}, Write Single Register response [{crc_str}]")
            }
        }
        0x0F | 0x10 => {
            // Write Multiple Coils / Registers: [slave, func, addr_hi, addr_lo, qty_hi, qty_lo, crc, crc]
            if frame.len() >= 8 {
                let addr = (u16::from(frame[2]) << 8) | u16::from(frame[3]);
                let qty = (u16::from(frame[4]) << 8) | u16::from(frame[5]);
                format!(
                    "Slave={slave}, Func=0x{func:02X} Success: Addr={addr}, Quantity={qty} [{crc_str}]"
                )
            } else {
                format!("Slave={slave}, Func=0x{func:02X} response [{crc_str}]")
            }
        }
        _ => format!(
            "Slave={slave}, Func=0x{func:02X}, Data={:02X?} [{crc_str}]",
            &frame[2..]
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_modbus_crc16() {
        // Standard Modbus RTU frame example:
        // Slave 0x01, Func 0x03, Addr 0x0000, Count 0x0002 -> CRC is 0xC40B (lo: 0xC4, hi: 0x0B)
        let frame_no_crc = [0x01, 0x03, 0x00, 0x00, 0x00, 0x02];
        let crc = modbus_crc16(&frame_no_crc);
        assert_eq!(crc, 0x0BC4); // in memory lo is 0xC4, hi is 0x0B

        let full_frame = append_crc16(&frame_no_crc);
        assert_eq!(
            full_frame,
            vec![0x01, 0x03, 0x00, 0x00, 0x00, 0x02, 0xC4, 0x0B]
        );
        assert!(verify_crc16(&full_frame));
    }

    #[test]
    fn test_build_modbus_frame() {
        let frame = build_modbus_frame(1, ModbusFunction::ReadHoldingRegisters, 0, 10);
        assert_eq!(frame.len(), 8);
        assert_eq!(frame[0], 0x01);
        assert_eq!(frame[1], 0x03);
        assert!(verify_crc16(&frame));
    }

    #[test]
    fn test_decode_modbus_response() {
        // Read 1 register response: Slave 1, Func 3, 2 bytes, Value 0x1234
        let resp = append_crc16(&[0x01, 0x03, 0x02, 0x12, 0x34]);
        let decoded = decode_modbus_response(&resp);
        assert!(decoded.contains("Registers (1 reg(s))"));
        assert!(decoded.contains("0x1234"));
        assert!(decoded.contains("CRC OK"));
    }

    #[test]
    fn test_decode_modbus_exception() {
        let exc = append_crc16(&[0x01, 0x83, 0x02]);
        let decoded = decode_modbus_response(&exc);
        assert!(decoded.contains("Modbus Exception"));
        assert!(decoded.contains("Illegal Data Address"));
    }

    #[test]
    fn test_decode_modbus_coils_response() {
        // Slave 1, Func 1, 1 byte of coil flags: 0x05 (bits 101 -> ON, OFF, ON)
        let resp = append_crc16(&[0x01, 0x01, 0x01, 0x05]);
        let decoded = decode_modbus_response(&resp);
        assert!(decoded.contains("Read Coils/Inputs (1 bytes)"));
        assert!(decoded.contains("CRC OK"));
    }

    #[test]
    fn test_decode_modbus_write_single_coil_response() {
        // Slave 1, Func 5, Addr 0x0010, Val 0xFF00 (ON)
        let resp = append_crc16(&[0x01, 0x05, 0x00, 0x10, 0xFF, 0x00]);
        let decoded = decode_modbus_response(&resp);
        assert!(decoded.contains("Write Single Coil at Addr=16: ON"));
        assert!(decoded.contains("CRC OK"));
    }

    #[test]
    fn test_decode_modbus_write_single_register_response() {
        // Slave 1, Func 6, Addr 0x0008, Val 0x03E8 (1000)
        let resp = append_crc16(&[0x01, 0x06, 0x00, 0x08, 0x03, 0xE8]);
        let decoded = decode_modbus_response(&resp);
        assert!(decoded.contains("Write Single Register at Addr=8: Value=0x03E8 (1000)"));
        assert!(decoded.contains("CRC OK"));
    }

    #[test]
    fn test_decode_modbus_corrupted_crc() {
        let mut resp = append_crc16(&[0x01, 0x03, 0x02, 0x12, 0x34]);
        // Corrupt the CRC byte
        let len = resp.len();
        resp[len - 1] ^= 0xFF;
        let decoded = decode_modbus_response(&resp);
        assert!(decoded.contains("CRC ERROR!"));
    }
}
