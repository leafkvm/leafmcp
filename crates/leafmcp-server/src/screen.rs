use std::io::Cursor;

use base64::Engine as _;
use image::ImageFormat as Codec;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use leafmcp_client::proto::{self, property::Prop, request, response};
use leafmcp_input::ScreenGeometry;
use leafmcp_types::{Error, ImageFormat, Result, ScreenshotArgs};
use rmcp::model::ContentBlock;
use serde::Serialize;

use crate::{LeafMcp, ToolOutput};

/// A captured frame, as it will be shown to the model.
pub struct Capture {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub geometry: ScreenGeometry,
}

#[derive(Serialize)]
struct CaptureInfo {
    /// Size of the image you received; mouse coordinates use it.
    width: u32,
    height: u32,
    /// Size of the captured frame on the target.
    source_width: u32,
    source_height: u32,
}

#[derive(Serialize)]
struct NoSignal {
    error: &'static str,
    stage: String,
    input_error: String,
    last_failure: String,
}

impl LeafMcp {
    /// Grabs a frame, scales it to `max_image_edge` and records the
    /// geometry for later mouse coordinates.
    pub async fn capture(&self, args: &ScreenshotArgs) -> Result<Capture> {
        let format = match args.format {
            ImageFormat::Jpeg => proto::ScreenshotFormat::Jpeg,
            ImageFormat::Png => proto::ScreenshotFormat::Png,
        };
        let quality = u32::from(args.quality.unwrap_or(self.args.jpeg_quality).clamp(1, 99));
        let reply = self
            .rpc
            .request(request::Req::RequestScreenshot(
                proto::RequestScreenshotRequest {
                    quality,
                    format: format as i32,
                },
            ))
            .await?;
        let Some(response::Resp::RequestScreenshot(shot)) = reply else {
            return Err(Error::Other("device returned no screenshot".to_owned()));
        };
        let original_mime = match args.format {
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Png => "image/png",
        };
        let decoded = image::load_from_memory(&shot.image)
            .map_err(|e| Error::Other(format!("undecodable screenshot: {e}")))?;
        let (source_width, source_height) = (decoded.width(), decoded.height());
        let longest = source_width.max(source_height);
        let limit = self.args.max_image_edge.max(64);
        let capture = if longest <= limit {
            Capture {
                bytes: shot.image,
                mime: original_mime,
                geometry: ScreenGeometry {
                    source_width,
                    source_height,
                    image_width: source_width,
                    image_height: source_height,
                },
            }
        } else {
            let scale = f64::from(limit) / f64::from(longest);
            let width = ((f64::from(source_width) * scale).round() as u32).max(1);
            let height = ((f64::from(source_height) * scale).round() as u32).max(1);
            let resized = decoded.resize_exact(width, height, FilterType::Triangle);
            let mut out = Cursor::new(Vec::new());
            let encoded = match args.format {
                ImageFormat::Jpeg => resized
                    .to_rgb8()
                    .write_with_encoder(JpegEncoder::new_with_quality(&mut out, quality as u8)),
                ImageFormat::Png => resized.write_to(&mut out, Codec::Png),
            };
            encoded.map_err(|e| Error::Other(format!("re-encoding the screenshot: {e}")))?;
            Capture {
                bytes: out.into_inner(),
                mime: original_mime,
                geometry: ScreenGeometry {
                    source_width,
                    source_height,
                    image_width: width,
                    image_height: height,
                },
            }
        };
        if let Ok(mut screen) = self.screen.lock() {
            *screen = Some(capture.geometry);
        }
        Ok(capture)
    }

    pub async fn screenshot(&self, args: &ScreenshotArgs) -> Result<ToolOutput> {
        if let Ok(Prop::VideoInputState(video)) = self.rpc.property("video_input_state").await
            && !video.ready
        {
            let report = NoSignal {
                error: "no usable video signal from the target (off, asleep, or no cable?)",
                stage: video.stage().as_str_name().to_owned(),
                input_error: video.error().as_str_name().to_owned(),
                last_failure: video.last_failure().as_str_name().to_owned(),
            };
            return Ok(ToolOutput {
                content: vec![
                    ContentBlock::json(report).map_err(|e| Error::Other(e.message.to_string()))?,
                ],
                is_error: true,
            });
        }
        let capture = self.capture(args).await?;
        let info = CaptureInfo {
            width: capture.geometry.image_width,
            height: capture.geometry.image_height,
            source_width: capture.geometry.source_width,
            source_height: capture.geometry.source_height,
        };
        Ok(ToolOutput {
            content: vec![
                ContentBlock::image(
                    base64::engine::general_purpose::STANDARD.encode(&capture.bytes),
                    capture.mime,
                ),
                ContentBlock::json(info).map_err(|e| Error::Other(e.message.to_string()))?,
            ],
            is_error: false,
        })
    }

    /// The geometry mouse coordinates refer to: the last screenshot, or the
    /// raw frame size if none was taken yet.
    pub async fn geometry(&self) -> Result<ScreenGeometry> {
        if let Some(geometry) = self.screen.lock().ok().and_then(|screen| *screen) {
            return Ok(geometry);
        }
        match self.rpc.property("video_input_state").await? {
            Prop::VideoInputState(video) if video.ready && video.width > 0 && video.height > 0 => {
                Ok(ScreenGeometry {
                    source_width: video.width,
                    source_height: video.height,
                    image_width: video.width,
                    image_height: video.height,
                })
            }
            _ => Err(Error::InvalidArgument(
                "no screenshot taken yet and no video signal to size coordinates by; call screenshot first"
                    .to_owned(),
            )),
        }
    }
}
