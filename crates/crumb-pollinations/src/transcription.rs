//! The multipart form of an OpenAI-compactible speech to text request.

use bytes::Bytes;
use crumb_llm::TranscriptionRequest;
use serde::Deserialize;

pub(crate) struct Form {
    pub(crate) content_type: String,
    pub(crate) body: Bytes,
}

#[derive(Deserialize)]
pub(crate) struct WireTranscription {
    pub(crate) text: String,
}

/// Creates multipart payload for transcription
pub(crate) fn form(request: &TranscriptionRequest) -> Form {
    let boundary = unused_boundary(&request.wav);
    let mut body = Vec::with_capacity(request.wav.len() + 512);
    let fields = [
        ("model", Some(request.model.as_str())),
        ("language", request.language.as_deref()),
        ("response_format", Some("json")),
    ];
    for (name, value) in fields {
        let Some(value) = value.map(|value| value.replace(['\r', '\n'], "")) else {
            continue;
        };
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
    ).as_bytes());
    body.extend_from_slice(&request.wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes()); //ending payload
    Form {
        content_type: format!("multipart/form-data; boundary={boundary}"),
        body: body.into(),
    }
}

/// Returns a boundary that doesn't occur in the audio payload
pub fn unused_boundary(wav: &[u8]) -> String {
    let mut suffix = 0_u32; // counter
    loop {
        // write the boundary and and keep updating until it doesn't occur in audio binary payload
        let boundary = format!("crumb-form-{suffix:08x}");
        if !wav
            .windows(boundary.len())
            .any(|win| win == boundary.as_bytes())
        {
            return boundary;
        }
        suffix += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::form;
    use crumb_llm::TranscriptionRequest;

    #[test]
    fn the_form_names_the_model_and_carries_the_recording() {
        let form = form(&TranscriptionRequest {
            model: "whisper\r\nX-Injected: 1".to_owned(),
            language: Some("en".to_owned()),
            wav: b"RIFFdata".to_vec(),
        });
        let body = String::from_utf8(form.body.to_vec()).expect("text fixture");
        assert_eq!(
            form.content_type,
            "multipart/form-data; boundary=crumb-form-00000000"
        );
        assert!(body.contains("name=\"model\"\r\n\r\nwhisperX-Injected: 1\r\n"));
        assert!(body.contains("name=\"language\"\r\n\r\nen\r\n"));
        assert!(body.contains("Content-Type: audio/wav\r\n\r\nRIFFdata\r\n"));
        assert!(body.ends_with("--crumb-form-00000000--\r\n"));
    }

    #[test]
    fn a_boundary_found_in_the_audio_is_not_used() {
        let form = form(&TranscriptionRequest {
            model: "whisper".to_owned(),
            language: None,
            wav: b"xxcrumb-form-00000000xx".to_vec(),
        });
        assert!(!String::from_utf8_lossy(&form.body).contains("name=\"language\""));
        assert!(form.content_type.ends_with("crumb-form-00000001"));
    }
}
