pub(crate) const FF_HINT: &str = "Check ffmpeg -version and ffprobe -version. Set FORMFRAME_FFMPEG and FORMFRAME_FFPROBE to compatible executables with the required codecs and filters.";

pub(crate) fn launch_error(e: impl std::fmt::Display) -> crate::HintError {
    crate::HintError {
        error: format!("FFmpeg/ffprobe launch failed: {e}"),
        hint: FF_HINT.into(),
        did_you_mean: None,
    }
}
