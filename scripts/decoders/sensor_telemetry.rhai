// Called by serialforge after framing & checksum validation (or on CRC mismatch with `crc_ok == false`).
// `frame` is a Map containing:
//   - `raw`: Array of ints (0..255)
//   - `crc_ok`: bool
//   - `fields`: Map of decoded TOML fields
//
// Return a Map to merge extra computed fields, annotations, or plot series into the inspector/plotter.
fn decode_frame(frame) {
    let out = #{};
    let fields = frame.fields;

    if !frame.crc_ok {
        out.annotation = "CRC MISMATCH";
        return out;
    }

    if fields.msg_type == "TELEMETRY" {
        if fields.temperature_c > 85.0 {
            out.annotation = "OVERHEAT";
        }
        out.temp_f = fields.temperature_c * 1.8 + 32.0;
    } else if fields.msg_type == "ERROR" {
        let code = -1;
        if frame.raw.len() > 8 {
            code = frame.raw[8];
        }
        out.annotation = "Device error code: " + code;
    }

    out
}
