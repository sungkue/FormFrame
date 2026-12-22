// OpSpec source. After editing, sync the derived JSON schema and documentation via
// cargo test --test p1_doc_drift_gate sync_repo_docs_and_schema -- --ignored
#![allow(
    clippy::approx_constant,
    clippy::excessive_precision,
    clippy::needless_update
)]

use super::{AddlProps, ConstVal, FieldSpec, RefGroup, SchemaSpec, TypeSpec};

pub const OP_EDIT_REF_GROUP: RefGroup = RefGroup::C;
pub const OP_EDIT_REF_DESC: &str = "**Multi-shot cutscene editor**: stitch MP4 clips with `xfade` transitions and mix multi-track BGM/SFX audio";
pub const OP_EDIT_REF_KEYS: &str = "`clips` (`video`, `trim`, `fade_in_s`, `fade_out_s`, `transition`), `audio_tracks` (`audio`, `start_s`, `trim`, `volume`, `fade_in_s`, `fade_out_s`, `loop`), `text`, `width`, `height`, `fps`, `codec`";
pub const OP_EDIT_AGENTS_GOAL: &str = "편집";
pub const OP_EDIT_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Combine video clips and audio tracks into an edited cutscene; text adds titles and subtitles.",
    ),
    required: &["op", "clips", "output"],
    properties: &[
        FieldSpec {
            name: "async",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Queue on the daemon and reply at once with job_id; poll job-status or job-wait.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "audio_filter",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Raw ffmpeg filters on the final audio mix"),
                description: Some(
                    "Raw ffmpeg audio filter chain applied to the final audio before AAC encoding (after amix, which sums its inputs at their volume with normalize=0 and no limiter, e.g. alimiter=limit=0.9).",
                ),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "audio_meter",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Return a loudness/spectrum meter of the output"),
                description: Some(
                    "true: decode the written output's audio (48 kHz stereo f32, about 40 ms per audio minute) and return result.audio_meter: BS.1770 loudness, sample peak, RMS, clipped samples, spectrum bands and centroid per row, silence spans. Without a written file (dry_run) or without audio it is ignored and listed in adjusted.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "audio_tracks",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Audio files mixed onto the output timeline. They replace the clips' own audio unless keep_clip_audio is true.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["audio"],
                    properties: &[
                        FieldSpec {
                            name: "audio",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Audio file path this track plays."),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "fade_in_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Seconds of audio fade-in at the track's start."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "fade_out_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds of audio fade-out before the track's played end.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "filter",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                title: Some("Raw ffmpeg audio filters applied to this track"),
                                description: Some(
                                    "Raw ffmpeg audio filter chain for this track, placed after trim, aresample=48000 and stereo aformat, before loop, length trim, volume, fades and start_s delay.",
                                ),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "loop",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "true repeats the track until the timeline ends; false plays it once.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "start_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Output seconds where the track starts; a mark expression is accepted. Default 0; a start at or after the timeline end drops the track.",
                                ),
                                minimum: Some(0.0),
                                x_time: Some("s:edit"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "trim",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Span [start, end] in seconds kept from the audio file. Omitted: the whole file.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(2),
                                max_items: Some(2),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "volume",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Gain multiplier of the track (1 = unchanged)."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clips",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Clips joined in order on the output timeline. Each gives one of video, image or color.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec {
                            name: "color",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Flat sRGB colour card held for duration_s"),
                                description: Some(
                                    "Flat colour, sRGB 0..255 [r, g, b], filling the whole frame for duration_s (card background, dip to a colour). It has no size: an edit of colour clips only needs width and height.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("integer"),
                                    minimum: Some(0.0),
                                    maximum: Some(255.0),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "duration_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Seconds an image or color clip lasts"),
                                description: Some(
                                    "Length of an image or color clip; required for them, not allowed with video (a video lasts as long as its file). trim cuts inside it.",
                                ),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "events",
                            schema: SchemaSpec {
                                description: Some(
                                    "Shot events/marks of this clip, in source seconds; inline or JSON path. Events inside trim trigger event_audio; a marks table names start_s times.",
                                ),
                                ref_name: Some("edit_events_source"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "fade_in_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds of fade from black at the clip's start. Must not exceed the trimmed clip length.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "fade_out_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds of fade to black at the clip's end. Must not exceed the trimmed clip length.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "filter",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                title: Some("Raw ffmpeg video filters applied to this clip"),
                                description: Some(
                                    "Raw ffmpeg video filter chain for this clip, placed in the filter graph after trim and setpts and before the fit scale, setsar=1, fps, format and fades: source pixels in, any size out.",
                                ),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "image",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                title: Some("Still picture file shown for duration_s"),
                                description: Some(
                                    "Picture file (PNG, JPEG) shown still for duration_s; when it is the first clip with a size of its own, its size is the default width and height.",
                                ),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "transition",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("object"),
                                title: Some("Blend in from the previous clip, video and audio"),
                                description: Some(
                                    "Blend from the previous clip over duration_s seconds; give exactly one of type or filter. The overlap starts at result.clip_starts_s[i] on the output timeline and also crossfades the audio (acrossfade).",
                                ),
                                required: &["duration_s"],
                                properties: &[
                                    FieldSpec {
                                        name: "duration_s",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            description: Some(
                                                "Seconds this clip overlaps the previous one. Must be shorter than both clips; the timeline shortens by it.",
                                            ),
                                            exclusive_minimum: Some(0.0),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "filter",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("string"),
                                            title: Some(
                                                "Custom two-input ffmpeg filter instead of xfade",
                                            ),
                                            description: Some(
                                                "Raw ffmpeg two-input video filter used in place of xfade: inputs are the timeline so far and this clip, one output. duration_s still sets the overlap the timeline subtracts. Example: xfade=transition=custom:expr='...':duration=0.5:offset=<result.clip_starts_s[i]>.",
                                            ),
                                            min_length: Some(1),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "type",
                                        schema: SchemaSpec {
                                            title: Some("Named ffmpeg xfade look of the blend"),
                                            description: Some(
                                                "ffmpeg xfade transition of the same name (xfade=transition=<type>:duration=<duration_s>:offset=<clip start>); A is the timeline so far, B this clip. fade: crossfade, every pixel blends from A to B. dissolve: each pixel switches from A to B at its own random moment, no blending (a noise dissolve, not a crossfade). distance: crossfade in which pixels whose colour differs most between A and B switch first. fadefast / fadeslow: crossfade in which pixels that differ more / less between A and B change sooner. fadeblack / fadewhite / fadegrays: fade through black / white / greyscale. hblur: crossfade under a horizontal blur that peaks mid-transition. pixelize: crossfade under square pixelation that peaks mid-transition. zoomin: zoom into the centre of A, then crossfade to B. wipeleft / wiperight / wipeup / wipedown: B replaces A behind a hard straight edge moving toward that side. wipetl / wipetr / wipebl / wipebr: A shrinks as a rectangle into that corner (top-left, top-right, bottom-left, bottom-right), uncovering B. smoothleft / smoothright / smoothup / smoothdown: wipe with a soft edge moving toward that side. diagtl / diagtr / diagbl / diagbr: soft diagonal wipe moving toward that corner. hlslice / hrslice / vuslice / vdslice: B fills 10 slices in a sweep toward the left / right (vertical slices) or up / down (horizontal slices). hlwind / hrwind / vuwind / vdwind: wipe with a ragged, wind-blown edge moving left / right / up / down. slideleft / slideright / slideup / slidedown: A and B move together toward that side, B entering from the opposite side. coverleft / coverright / coverup / coverdown: B slides in toward that side over a still A. revealleft / revealright / revealup / revealdown: A slides out toward that side, uncovering a still B. circleopen / circleclose: B appears in a soft circle growing from the centre / closing in from the edges. vertopen / vertclose: B opens out from the vertical centre line / closes in from the left and right edges; horzopen / horzclose: the same about the horizontal centre line / from the top and bottom edges. circlecrop / rectcrop: A shrinks to a circle / rectangle on black, then B grows out of it. radial: B sweeps in around the centre like a clock hand. squeezeh / squeezev: A is squeezed vertically / horizontally onto the centre line, uncovering B. Aliases: crossfade = fade (linear mix of the encoded pixel values); dip_black / dip_white = fadeblack / fadewhite (dip through black / white); push_left / push_right / push_up / push_down = slideleft / slideright / slideup / slidedown (both pictures move); dissolve stays random per-pixel noise, not a crossfade. The installed ffmpeg must know the name and defines the exact look; its error is returned as is. custom needs an expression: use filter.",
                                            ),
                                            enum_vals: Some(&[
                                                ConstVal::Str("fade"),
                                                ConstVal::Str("wipeleft"),
                                                ConstVal::Str("wiperight"),
                                                ConstVal::Str("wipeup"),
                                                ConstVal::Str("wipedown"),
                                                ConstVal::Str("slideleft"),
                                                ConstVal::Str("slideright"),
                                                ConstVal::Str("slideup"),
                                                ConstVal::Str("slidedown"),
                                                ConstVal::Str("circlecrop"),
                                                ConstVal::Str("rectcrop"),
                                                ConstVal::Str("distance"),
                                                ConstVal::Str("fadeblack"),
                                                ConstVal::Str("fadewhite"),
                                                ConstVal::Str("radial"),
                                                ConstVal::Str("smoothleft"),
                                                ConstVal::Str("smoothright"),
                                                ConstVal::Str("smoothup"),
                                                ConstVal::Str("smoothdown"),
                                                ConstVal::Str("circleopen"),
                                                ConstVal::Str("circleclose"),
                                                ConstVal::Str("vertopen"),
                                                ConstVal::Str("vertclose"),
                                                ConstVal::Str("horzopen"),
                                                ConstVal::Str("horzclose"),
                                                ConstVal::Str("dissolve"),
                                                ConstVal::Str("pixelize"),
                                                ConstVal::Str("diagtl"),
                                                ConstVal::Str("diagtr"),
                                                ConstVal::Str("diagbl"),
                                                ConstVal::Str("diagbr"),
                                                ConstVal::Str("hlslice"),
                                                ConstVal::Str("hrslice"),
                                                ConstVal::Str("vuslice"),
                                                ConstVal::Str("vdslice"),
                                                ConstVal::Str("hblur"),
                                                ConstVal::Str("fadegrays"),
                                                ConstVal::Str("wipetl"),
                                                ConstVal::Str("wipetr"),
                                                ConstVal::Str("wipebl"),
                                                ConstVal::Str("wipebr"),
                                                ConstVal::Str("squeezeh"),
                                                ConstVal::Str("squeezev"),
                                                ConstVal::Str("zoomin"),
                                                ConstVal::Str("fadefast"),
                                                ConstVal::Str("fadeslow"),
                                                ConstVal::Str("hlwind"),
                                                ConstVal::Str("hrwind"),
                                                ConstVal::Str("vuwind"),
                                                ConstVal::Str("vdwind"),
                                                ConstVal::Str("coverleft"),
                                                ConstVal::Str("coverright"),
                                                ConstVal::Str("coverup"),
                                                ConstVal::Str("coverdown"),
                                                ConstVal::Str("revealleft"),
                                                ConstVal::Str("revealright"),
                                                ConstVal::Str("revealup"),
                                                ConstVal::Str("revealdown"),
                                                ConstVal::Str("crossfade"),
                                                ConstVal::Str("dip_black"),
                                                ConstVal::Str("dip_white"),
                                                ConstVal::Str("push_left"),
                                                ConstVal::Str("push_right"),
                                                ConstVal::Str("push_up"),
                                                ConstVal::Str("push_down"),
                                            ]),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                ],
                                additional_properties: AddlProps::Closed,
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "trim",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Source span [start, end] in seconds kept from the clip. Omitted: the whole source.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(2),
                                max_items: Some(2),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "video",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Media file of this clip. A clip has exactly one of video, image or color.",
                                ),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "codec",
            schema: SchemaSpec {
                description: Some(
                    "h264 auto-picks a GPU or CPU encoder; other names force that ffmpeg encoder. A missing encoder is an error.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("h264"),
                    ConstVal::Str("mpeg4"),
                    ConstVal::Str("h264_nvenc"),
                    ConstVal::Str("h264_mf"),
                    ConstVal::Str("h264_videotoolbox"),
                    ConstVal::Str("libx264"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_run",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Validate and plan only (status planned, cost); nothing runs or is written.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "encoding_profile",
            schema: SchemaSpec {
                description: Some(
                    "MP4 encoding settings. quality keeps the current video and AAC defaults. legacy requests the earlier video and AAC settings for compatibility.",
                ),
                default: Some(ConstVal::Str("quality")),
                enum_vals: Some(&[ConstVal::Str("quality"), ConstVal::Str("legacy")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "event_audio",
            schema: SchemaSpec {
                title: Some("Sounds played at clip events"),
                ref_name: Some("edit_event_audio"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fit",
            schema: SchemaSpec {
                title: Some("How off-aspect clips fill the frame"),
                description: Some(
                    "How a clip whose aspect ratio differs from width x height fills the frame: pad scales it to fit inside and centers it on black (without fit, each such clip is listed in adjusted as aspect_padded), crop scales it to cover and cuts the center, stretch scales each axis to the frame.",
                ),
                default: Some(ConstVal::Str("pad")),
                enum_vals: Some(&[
                    ConstVal::Str("pad"),
                    ConstVal::Str("crop"),
                    ConstVal::Str("stretch"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Output frame rate"),
                description: Some(
                    "Output frames per second, default the first clip's frame rate; 30 when the first clip is an image or color.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "height",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Output video height in px"),
                description: Some(
                    "Output video height in px, default the height of the first clip that has a size (a video or image; a color clip has none).",
                ),
                minimum: Some(2.0),
                maximum: Some(8192.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keep_clip_audio",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Mix clips' own audio with audio_tracks"),
                description: Some(
                    "With audio_tracks: true mixes the clips' own audio (trimmed with each clip, crossfaded at transitions) with the tracks and event sounds; false (default) uses only the tracks and lists each clip that has an audio stream in adjusted (replaced_by_audio_tracks). Without audio_tracks the clips' audio is used either way.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "marks",
            schema: SchemaSpec {
                ref_name: Some("marks"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("edit")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("MP4 file path the edited video is written to."),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_json",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Also save the result JSON to this path (not inside a batch)."),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "text",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Text cards over the edited video"),
                description: Some(
                    "One line of text per entry, drawn with the shot ui text path (installed fonts; Linux reads TrueType fonts from the usual font folders) and overlaid on the edited video. Entries shown together in one position stack in list order, top to bottom. result.text_cards counts them; a character the font lacks is listed in adjusted (glyphs_missing_in_font).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["text"],
                    properties: &[
                        FieldSpec {
                            name: "bold",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some("Bold face (weight 700)."),
                                default: Some(ConstVal::Bool(false)),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "box",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "Draw a 55% black box behind the text, padded by 0.3 of its size.",
                                ),
                                default: Some(ConstVal::Bool(true)),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "color",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Text colour [r, g, b] in sRGB 0..255. Default white.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    minimum: Some(0.0),
                                    maximum: Some(255.0),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "end_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Output second the card disappears (not shown on that frame, so the next card can start there). Default: the end of the edit.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "font",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Font family name. Default: the system default face, Korean-capable first on Linux.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "position",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Horizontally centred; bottom and top keep 6% of the frame height from the edge.",
                                ),
                                enum_vals: Some(&[
                                    ConstVal::Str("bottom"),
                                    ConstVal::Str("top"),
                                    ConstVal::Str("center"),
                                ]),
                                default: Some(ConstVal::Str("bottom")),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "size_px",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Text height in output pixels. Default: frame height / 18.",
                                ),
                                minimum: Some(4.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "start_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Output second the card appears. Default 0."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "text",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("One line of text (no line breaks)."),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "threads",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("ffmpeg thread count; 0 = ffmpeg chooses"),
                description: Some(
                    "Omit to share daemon thread capacity across inputs, filters and the encoder. Zero lets ffmpeg choose.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "width",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Output video width in px"),
                description: Some(
                    "Output video width in px, default the width of the first clip that has a size (a video or image; a color clip has none).",
                ),
                minimum: Some(2.0),
                maximum: Some(8192.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_FRAMING_QA_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_FRAMING_QA_REF_DESC: &str = "Fast renderless (<5ms) cinematic framing & spatial QA: screen coverage, headroom, `out_of_frame_spans` (head/limbs/weapon tips), `mesh_penetration_spans`, **180° Line-of-Action violations**, and actionable `suggested_patches`";
pub const OP_FRAMING_QA_REF_KEYS: &str = "`camera`/`camera_keys`/`cuts`, `weapon_tips`, `line_of_action`, `near_clearance`, `camera_out`, `track_space`";
pub const OP_FRAMING_QA_AGENTS_GOAL: &str = "편집";
pub const OP_FRAMING_QA_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Measure shot framing without rendering: subject or landmarks cut by frame edges, near clipping, 180-degree line.",
    ),
    required: &["op"],
    properties: &[
        FieldSpec {
            name: "actors",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Extra actors sampled with the top-level model. Each sets its own model, placement, clip and beats.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["model"],
                    properties: &[
                        FieldSpec {
                            name: "additive_layers",
                            schema: SchemaSpec {
                                ref_name: Some("shot_additive_layers"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "beats",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Timed clip segments for this actor, in time order. Each plays a clip and moves the root from -> to.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("object"),
                                    required: &["t0", "t1", "clip"],
                                    properties: &[
                                        FieldSpec {
                                            name: "chain_root",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("boolean"),
                                                title: Some(
                                                    "Continue from previous beat's root pos and yaw",
                                                ),
                                                description: Some(
                                                    "Continue from the previous beat's final root position and yaw; from/to become relative to that origin.",
                                                ),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "clip",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                description: Some(
                                                    "Clip name played during this beat, from the actor's model.",
                                                ),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "clip_t0",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                description: Some(
                                                    "Optional clip playback start offset in seconds.",
                                                ),
                                                default: Some(ConstVal::Num(0.0)),
                                                minimum: Some(0.0),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "clip_t1",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                description: Some(
                                                    "Optional clip playback end clamp in seconds.",
                                                ),
                                                minimum: Some(0.0),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "crossfade_s",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                description: Some(
                                                    "Seconds this beat blends in from the previous one (smoothstep). Raised to cover overlap with the previous beat; not with inertialize.",
                                                ),
                                                minimum: Some(0.0),
                                                x_time: Some("len:s"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "ease",
                                            schema: SchemaSpec {
                                                description: Some(
                                                    "Curve of the from -> to root travel over the beat; clip time is not eased. Omitted = linear.",
                                                ),
                                                ref_name: Some("curve"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "from",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                description: Some(
                                                    "Beat-start root offset [x,y,z,yaw_deg] in actor placement frame. xyz model units, yaw deg about +Y. Omitted = previous beat's to (zeros with chain_root).",
                                                ),
                                                items: Some(&SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                }),
                                                min_items: Some(4),
                                                max_items: Some(4),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "loop",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("boolean"),
                                                description: Some(
                                                    "Repeat the clip instead of holding its last frame. With clip_t1 it loops clip_t0..clip_t1.",
                                                ),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "mark",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                title: Some(
                                                    "Beat name for <mark> / <mark>:end times",
                                                ),
                                                description: Some(
                                                    "Names this item for time fields: <mark> = its start, <mark>:end = its end (letters, digits, _ and -).",
                                                ),
                                                min_length: Some(1),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "model",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                description: Some(
                                                    "Optional external GLB evaluated by bone-name matching onto the actor skeleton.",
                                                ),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "speed",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                title: Some(
                                                    "Clip seconds per shot second; default 1",
                                                ),
                                                description: Some(
                                                    "Playback rate: clip seconds per shot second (clip time = clip_t0 + (t - t0) x speed), >= 0, default 1.",
                                                ),
                                                minimum: Some(0.0),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "t0",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                description: Some(
                                                    "Beat start, actor timeline seconds. Must increase from beat to beat.",
                                                ),
                                                minimum: Some(0.0),
                                                x_time: Some("s:actor"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "t1",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                description: Some(
                                                    "Beat end, actor timeline seconds. The last beat's t1 sets the actor's duration.",
                                                ),
                                                exclusive_minimum: Some(0.0),
                                                x_time: Some("s:actor"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "to",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                description: Some(
                                                    "Beat-end root offset [x,y,z,yaw_deg]; eased from `from` over the beat. Omitted = from (no travel). Yaw takes the shortest turn.",
                                                ),
                                                items: Some(&SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                }),
                                                min_items: Some(4),
                                                max_items: Some(4),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "transition_frames",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("integer"),
                                                description: Some(
                                                    "Inertialize decay length, output frames (at fps). Read only with transition_mode inertialize.",
                                                ),
                                                default: Some(ConstVal::Num(8.0)),
                                                minimum: Some(1.0),
                                                x_time: Some("len:f"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "transition_mode",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                description: Some(
                                                    "crossfade blends poses over crossfade_s; inertialize decays the pose jump. inertialize uses transition_frames and rejects crossfade_s.",
                                                ),
                                                default: Some(ConstVal::Str("crossfade")),
                                                enum_vals: Some(&[
                                                    ConstVal::Str("crossfade"),
                                                    ConstVal::Str("inertialize"),
                                                ]),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                    ],
                                    x_span: &["t0", "t1"],
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "bounds_clamp",
                            schema: SchemaSpec {
                                title: Some("Keeps the actor root inside XZ box and walls"),
                                ref_name: Some("bounds_clamp"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "clip",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Base clip played before the first beat. Omitted = @rest (rest pose).",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "flight_6dof",
                            schema: SchemaSpec {
                                title: Some("Flight solve; framing-qa keeps static placement"),
                                ref_name: Some("flight_6dof"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "inherit_state",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "Start where initial_state left this actor (matched by label, else index).",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "label",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Actor name in marks (<label>:<event>) and binds; default the actor index.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "locomotion",
                            schema: SchemaSpec {
                                ref_name: Some("locomotion"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "model",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Model file loaded for this actor."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "motion_6dof",
                            schema: SchemaSpec {
                                title: Some(
                                    "6-DOF physics: free, orbit, takeoff, landing, reentry",
                                ),
                                ref_name: Some("solver_6dof"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "offset",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some(
                                    "Placement translation: p = offset + R(rot_deg) * (scale * p)",
                                ),
                                description: Some(
                                    "Translation of the actor placement T*R*S: p = offset + R(rot_deg) * (scale * p). Beats move the actor within it; for 6-DOF actors see flight_6dof and solver_6dof for how it composes with the solved motion.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "rig_roles",
                            schema: SchemaSpec {
                                ref_name: Some("rig_roles"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "rot_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Actor placement rotation, Euler deg"),
                                description: Some(
                                    "Euler degrees [x,y,z], R = Rz*Ry*Rx: rotate about X first, then Y, then Z, about fixed axes (same as intrinsic Z, Y', X''); every rot_deg field uses this order. Rotation of the actor placement (see offset).",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "sample_fps",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Stop-motion: steps the animation clock"),
                                description: Some(
                                    "Quantize this actor's animation time to floor(t*sample_fps)/sample_fps (stop-motion).",
                                ),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "scale",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Actor per-axis scale, applied before rotation"),
                                description: Some(
                                    "Per-axis scale along the actor's own axes, applied before rot_deg in the actor placement (see offset).",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                max_items: Some(16),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "additive_layers",
            schema: SchemaSpec {
                ref_name: Some("shot_additive_layers"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "async",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Queue on the daemon and reply at once with job_id; poll job-status or job-wait.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "auto",
            schema: SchemaSpec {
                ref_name: Some("shot_auto"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "beats",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Timed clip segments for the top-level model, in time order. Each plays a clip and moves the root from -> to.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["t0", "t1", "clip"],
                    properties: &[
                        FieldSpec {
                            name: "chain_root",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                title: Some("Continue from previous beat's root pos and yaw"),
                                description: Some(
                                    "Continue from the previous beat's final root position and yaw; from/to become relative to that origin.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "clip",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Clip name played during this beat, from the top-level model.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "clip_t0",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Optional clip playback start offset in seconds.",
                                ),
                                default: Some(ConstVal::Num(0.0)),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "clip_t1",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Optional clip playback end clamp in seconds."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "crossfade_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds this beat blends in from the previous one (smoothstep). Raised to cover overlap with the previous beat; not with inertialize.",
                                ),
                                minimum: Some(0.0),
                                x_time: Some("len:s"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "ease",
                            schema: SchemaSpec {
                                description: Some(
                                    "Curve of the from -> to root travel over the beat; clip time is not eased. Omitted = linear.",
                                ),
                                ref_name: Some("curve"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "from",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Beat-start root offset [x,y,z,yaw_deg] in actor placement frame. xyz model units, yaw deg about +Y. Omitted = previous beat's to (zeros with chain_root).",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(4),
                                max_items: Some(4),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "loop",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "Repeat the clip instead of holding its last frame. With clip_t1 it loops clip_t0..clip_t1.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mark",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                title: Some("Beat name for <mark> / <mark>:end times"),
                                description: Some(
                                    "Names this item for time fields: <mark> = its start, <mark>:end = its end (letters, digits, _ and -).",
                                ),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "model",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Optional external GLB evaluated by bone-name matching onto the actor skeleton.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "speed",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Clip seconds per shot second; default 1"),
                                description: Some(
                                    "Playback rate: clip seconds per shot second (clip time = clip_t0 + (t - t0) x speed), >= 0, default 1.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "t0",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Beat start, actor timeline seconds. Must increase from beat to beat.",
                                ),
                                minimum: Some(0.0),
                                x_time: Some("s:actor"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "t1",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Beat end, actor timeline seconds. The last beat's t1 sets the actor's duration.",
                                ),
                                exclusive_minimum: Some(0.0),
                                x_time: Some("s:actor"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "to",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Beat-end root offset [x,y,z,yaw_deg]; eased from `from` over the beat. Omitted = from (no travel). Yaw takes the shortest turn.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(4),
                                max_items: Some(4),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "transition_frames",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Inertialize decay length, output frames (at fps). Read only with transition_mode inertialize.",
                                ),
                                default: Some(ConstVal::Num(8.0)),
                                minimum: Some(1.0),
                                x_time: Some("len:f"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "transition_mode",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "crossfade blends poses over crossfade_s; inertialize decays the pose jump. inertialize uses transition_frames and rejects crossfade_s.",
                                ),
                                default: Some(ConstVal::Str("crossfade")),
                                enum_vals: Some(&[
                                    ConstVal::Str("crossfade"),
                                    ConstVal::Str("inertialize"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    x_span: &["t0", "t1"],
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bone_roles",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Bone name to framing role, overrides name rule"),
                description: Some(
                    "Bone name -> framing role, used instead of the name rule for that bone in every actor that has it. Name rule without an entry: whole words of the name (split at non-letters, case changes, letter/digit changes) - sword/blade/weapon/spear/staff/axe/bow/wand/hammer/gun/tip/prop -> weapon_tip, head/skull/jaw -> head, hand/wrist/palm -> hand (weapon_tip when a vertex is over 0.40 from the bone origin), foot/ankle/toe/paw -> foot, else body. A name no actor has is listed in adjusted (no_such_bone).",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    enum_vals: Some(&[
                        ConstVal::Str("head"),
                        ConstVal::Str("hand"),
                        ConstVal::Str("foot"),
                        ConstVal::Str("weapon_tip"),
                        ConstVal::Str("body"),
                    ]),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bounds_clamp",
            schema: SchemaSpec {
                title: Some("Keeps the actor root inside XZ box and walls"),
                ref_name: Some("bounds_clamp"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "camera",
            schema: SchemaSpec {
                description: Some(
                    "Camera rig sampled each frame for the framing checks. mode first_person is not supported here.",
                ),
                ref_name: Some("camera_rig"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "camera_keys",
            schema: SchemaSpec {
                ref_name: Some("camera_keys_list"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "camera_mode",
            schema: SchemaSpec {
                title: Some("first_person unsupported: ignored, in adjusted"),
                description: Some(
                    "framing-qa samples third-person cameras only: first_person here (or camera.mode / cuts[].camera.mode first_person) runs as a third-person camera and is listed in adjusted (unsupported_in_framing_qa); camera.shot_size first_person is an unknown shot_size here. shot with framing_qa: true checks a first-person camera.",
                ),
                enum_vals: Some(&[ConstVal::Str("third_person"), ConstVal::Str("first_person")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "camera_out",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Path for the per-frame camera track JSON"),
                description: Some(
                    "JSON per-frame camera track: pos, target and up (world), rot_quat as a quaternion [x,y,z,w] of the camera axes (+x right, +y up, +z back; it looks along -Z), fov_deg, shake_offset. track_space unity mirrors Z.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Base clip of the top-level model before its first beat. Omitted = @rest (rest pose).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cuts",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Camera cuts: each cut's fields override the job's for its frame span. Spans run in order; cut boundaries feed the 180-degree check.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec {
                            name: "camera",
                            schema: SchemaSpec {
                                description: Some(
                                    "Camera rig for this cut; replaces the top-level camera.",
                                ),
                                ref_name: Some("camera_rig"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "camera_keys",
                            schema: SchemaSpec {
                                ref_name: Some("camera_keys_list"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "end_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Last frame of this cut (inclusive), default the longest actor clip.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "fov_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("This cut's default vertical FOV, deg"),
                                description: Some(
                                    "This cut's default vertical field of view in degrees (frame top to bottom), as the top-level fov_deg.",
                                ),
                                minimum: Some(1.0),
                                exclusive_maximum: Some(179.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Check only this frame for the cut; replaces start_frame/end_frame.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "handheld_drift",
                            schema: SchemaSpec {
                                description: Some(
                                    "Handheld drift for this cut; replaces the top-level handheld_drift.",
                                ),
                                ref_name: Some("camera_handheld_drift"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "start_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "First frame of this cut (inclusive), default 0.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "default_lights",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Not read: framing-qa does not render."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_run",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Validate and plan only (status planned, cost); nothing runs or is written.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "end_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Last checked frame (inclusive), default the longest actor clip.",
                ),
                minimum: Some(0.0),
                x_time: Some("f:output"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "flight_6dof",
            schema: SchemaSpec {
                title: Some("Flight solve; framing-qa keeps static placement"),
                ref_name: Some("flight_6dof"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true: flag frames where the camera eye is within near_clearance of the floor. Floor Y = floor_y, else the actors' lowest bound.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Floor height, world Y (m); setting it turns on the floor check.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "follow_actor",
            schema: SchemaSpec {
                description: Some(
                    "Camera moves with this actor's (or bone's) motion delta. Integer = actor index.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        properties: &[
                            FieldSpec {
                                name: "actor",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("integer"),
                                    title: Some("Actor index: model first if set, then actors[]"),
                                    description: Some(
                                        "Actor index: the top-level model (when set) is 0, then actors[] in order; default 0.",
                                    ),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "axes",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    description: Some(
                                        "World X/Y/Z of the motion the camera follows; false drops that axis.",
                                    ),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("boolean"),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    min_items: Some(3),
                                    max_items: Some(3),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "bone",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    description: Some(
                                        "Bone whose motion is followed; omitted = actor placement origin.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "damping_s",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Follow lag time constant, s; 0 = rigid. Default follow_damping_s (0.15).",
                                    ),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "offset",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    description: Some(
                                        "World-axes camera shift added to the damped follow motion.",
                                    ),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    min_items: Some(3),
                                    max_items: Some(3),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                        ],
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "follow_bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Bone the camera follows when follow_actor gives none. Alone (no follow_actor/follow_damping_s): 3-frame smoothed follow.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "follow_damping_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Follow lag time constant, s, when follow_actor.damping_s is unset; 0 = rigid. Default 0.15.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fov_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Default vertical FOV, deg; camera overrides"),
                description: Some(
                    "Default vertical field of view in degrees (frame top to bottom; horizontal = 2*atan(tan(v/2) * width/height)), default 38; camera.fov_deg and camera_keys[].fov_deg override it.",
                ),
                minimum: Some(1.0),
                exclusive_maximum: Some(179.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Frames per second at which frames are sampled. Default 30."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Check only this frame; replaces start_frame/end_frame."),
                minimum: Some(0.0),
                x_time: Some("f:output"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "framing_margin",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Edge inset, fraction of frame size; landmarks past it count as out of frame.",
                ),
                minimum: Some(0.0),
                maximum: Some(0.45),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "handheld_drift",
            schema: SchemaSpec {
                description: Some(
                    "Slow Perlin drift of camera eye, target and roll; false = off. Overrides camera.handheld_drift.",
                ),
                ref_name: Some("camera_handheld_drift"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "height",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Frame height in px, default size."),
                minimum: Some(1.0),
                maximum: Some(8192.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hitstops",
            schema: SchemaSpec {
                description: Some("Pauses that freeze actor animation time at t for duration_s."),
                ref_name: Some("hitstops"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "label",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Actor 0 name in marks and binds"),
                description: Some(
                    "Name of the top-level model (actor 0) in marks (<label>:<event>) and binds; default \"0\".",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "line_of_action",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "180-degree axis as two world XZ points. Omitted: first two actors' hips (one actor: hips and facing).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(2),
                    max_items: Some(2),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "line_of_action_rule",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Fail status when a cut crosses the 180 line"),
                description: Some(
                    "true: a cut whose camera eye changes side of the line of action sets framing status fail (gate: a line_of_action_180 issue). Default false: crossings are listed in line_of_action_violations and do not change status.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "locomotion",
            schema: SchemaSpec {
                ref_name: Some("locomotion"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "marks",
            schema: SchemaSpec {
                ref_name: Some("marks"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_issues",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Most issue rows the reply lists."),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Model file loaded as actor 0, before actors[]. Optional when actors is given.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_6dof",
            schema: SchemaSpec {
                title: Some("6-DOF physics: free, orbit, takeoff, landing, reentry"),
                ref_name: Some("solver_6dof"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "near_clearance",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Min camera-eye distance to bone boxes and floor, m; closer = penetration (fail). Default 0.12.",
                ),
                minimum: Some(0.0),
                maximum: Some(5.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "offset",
            schema: SchemaSpec {
                title: Some("World translation of the top-level model"),
                description: Some(
                    "Translation of the top-level model's placement; same T*R*S placement as shot actors[].offset.",
                ),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("framing-qa")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_json",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Also save the result JSON to this path (not inside a batch)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_mode",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "advisory (default): the full result. gate: status PASS/WARN/FAIL and failures[]: out_of_frame_pct (max_overshoot x 100 of a span), camera_penetration_cm (the span's minimum camera-eye clearance to the floor or a bone box x 100, world units read as metres: cm; larger is farther away, smaller is closer, unlike the depth-valued *_penetration_cm keys), line_of_action_180 (only with line_of_action_rule).",
                ),
                enum_vals: Some(&[ConstVal::Str("advisory"), ConstVal::Str("gate")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rig_roles",
            schema: SchemaSpec {
                ref_name: Some("rig_roles"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rot_deg",
            schema: SchemaSpec {
                title: Some("Top-level model rotation, Euler deg"),
                description: Some(
                    "Euler degrees [x,y,z], R = Rz*Ry*Rx: rotate about X first, then Y, then Z, about fixed axes (same as intrinsic Z, Y', X''); every rot_deg field uses this order. Placement rotation of the top-level model, like shot actors[].rot_deg.",
                ),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sample_fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Stop-motion: steps the animation clock"),
                description: Some(
                    "Quantize this actor's animation time to floor(t*sample_fps)/sample_fps (stop-motion).",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "scale",
            schema: SchemaSpec {
                description: Some(
                    "Per-axis scale [x,y,z] of the top-level model, before rot_deg. A single number fails at run (expected array).",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("number"),
                        exclusive_minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shake",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Impact shake: camera eye jitters, decaying linearly to 0."),
                required: &["frame", "duration_f", "amplitude"],
                properties: &[
                    FieldSpec {
                        name: "amplitude",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Peak camera eye offset of the shake, world units (m).",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "duration_f",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Shake length in frames from shake.frame; the amplitude fades linearly to 0.",
                            ),
                            minimum: Some(0.0),
                            x_time: Some("len:f"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("World frame at which the shake starts."),
                            minimum: Some(0.0),
                            x_time: Some("f:world"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "show_fp_camera",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Ignored here (render-only gizmo), in adjusted"),
                description: Some(
                    "Ignored by framing-qa and listed in adjusted (unsupported_in_framing_qa; also camera.show_fp_camera and cuts[].camera.show_fp_camera): the first-person camera gizmo is drawn only by a render; framing-qa renders nothing.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Default frame width and height in px, positive, default 512."),
                minimum: Some(1.0),
                maximum: Some(8192.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "start_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("First checked frame (inclusive), default 0."),
                minimum: Some(0.0),
                x_time: Some("f:output"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "time_scale_keys",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Speed-ramp keys for animation time"),
                description: Some(
                    "Speed keys {t in shot seconds, scale, curve}: scale eases from each key to the next by that key's curve (default linear; hold or step keeps it); the first key's scale holds before it and the last key's after. Simulation time integrates the scale.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["t", "scale"],
                    properties: &[
                        FieldSpec {
                            name: "curve",
                            schema: SchemaSpec {
                                description: Some(
                                    "Ease from this key's scale to the next; hold/step keep it until the next key.",
                                ),
                                enum_vals: Some(&[
                                    ConstVal::Str("linear"),
                                    ConstVal::Str("hold"),
                                    ConstVal::Str("step"),
                                    ConstVal::Str("ease"),
                                    ConstVal::Str("ease_in"),
                                    ConstVal::Str("ease_out"),
                                    ConstVal::Str("ease_in_out"),
                                    ConstVal::Str("smoothstep"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "scale",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Time speed multiplier at this key"),
                                description: Some(
                                    "Simulation speed multiplier (>= 0), no upper limit: physics, cloth and particles still step at 120 Hz of simulated time, so their cost grows with the integrated simulated time; vfx_fluid_2d follows the full clock unless max_frame_dt is set.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "t",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Key time, output seconds; keys must strictly increase.",
                                ),
                                minimum: Some(0.0),
                                x_time: Some("s:output"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "track_space",
            schema: SchemaSpec {
                description: Some("Axes of camera_out: gltf as is, unity mirrors Z. Default gltf."),
                enum_vals: Some(&[ConstVal::Str("gltf"), ConstVal::Str("unity")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "volumetric_scale",
            schema: SchemaSpec {
                title: Some("Not read: framing-qa does not render"),
                description: Some(
                    "Native resolution (1.0) by default. Explicit 0.25..1 scales local-light scatter and opted-in GPU passes only. Explicit \"auto\" uses 0.5 at >=921600 pixels, else 1. Smaller targets use depth-aware bilateral upsampling.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("number"),
                        minimum: Some(0.25),
                        maximum: Some(1.0),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        const_val: Some(ConstVal::Str("auto")),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "weapon_tips",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Extra tip points checked for leaving the frame. With one actor, body bones are then skipped.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("weapon_tip_marker"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "width",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Frame width, px; sets the aspect used for edge checks. Default size (512).",
                ),
                minimum: Some(1.0),
                maximum: Some(8192.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    any_of: &[
        SchemaSpec {
            required: &["model"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["actors"],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const OP_BEAT_DETECT_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_BEAT_DETECT_REF_DESC: &str =
    "Audio (WAV/MP3/OGG/FLAC/MP4) BPM, beat grid, downbeats, onsets, and energy peaks";
pub const OP_BEAT_DETECT_REF_KEYS: &str =
    "`audio`, `fps`, `min_bpm`, `max_bpm`, `sensitivity`, `beats_per_bar`, `max_duration_s`";
pub const OP_BEAT_DETECT_AGENTS_GOAL: &str = "편집";
pub const OP_BEAT_DETECT_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Analyze audio for tempo, beats, onsets, and energy peaks."),
    required: &["op", "audio"],
    properties: &[
        FieldSpec {
            name: "async",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Queue on the daemon and reply at once with job_id; poll job-status or job-wait.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "audio",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Audio file to analyse (any format ffmpeg decodes)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "beats_per_bar",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Beats per bar; every Nth beat from the strongest phase is a downbeat.",
                ),
                default: Some(ConstVal::Num(4.0)),
                minimum: Some(2.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_run",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Validate and plan only (status planned, cost); nothing runs or is written.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "energy_peak_ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Loudness share of max for energy_peaks"),
                description: Some(
                    "energy_peaks are onsets whose energy (sum over the onset hop and 3 neighbours) is >= energy_peak_ratio x the loudest onset's.",
                ),
                default: Some(ConstVal::Num(0.55)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Frame rate for the *_frames outputs: times x fps, rounded."),
                default: Some(ConstVal::Num(30.0)),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_bpm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Fastest tempo searched; also the shortest allowed beat period."),
                default: Some(ConstVal::Num(200.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "By default or at zero analyse the whole input. A positive duration in seconds cuts longer input and reports the cut in adjusted.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_bpm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Slowest tempo searched; also the longest allowed beat period."),
                default: Some(ConstVal::Num(60.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("beat-detect")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_json",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Also save the result JSON to this path (not inside a batch)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sensitivity",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Onset threshold divisor; higher = more onsets detected."),
                default: Some(ConstVal::Num(1.0)),
                minimum: Some(0.1),
                maximum: Some(3.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tempo_prior_bpm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Centre of the tempo prior in BPM."),
                default: Some(ConstVal::Num(120.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tempo_prior_weight",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Pull of tempo choice toward tempo_prior_bpm"),
                description: Some(
                    "Tempo prior: each candidate lag's onset correlation is divided by 1 + tempo_prior_weight * |log2(bpm / tempo_prior_bpm)|. 0 = no prior.",
                ),
                default: Some(ConstVal::Num(0.12)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_SOUND_REF_GROUP: RefGroup = RefGroup::C;
pub const OP_SOUND_REF_DESC: &str = "Procedural sound: synthesis, modal impacts, voices, spatial binding to shot tracks, loudness meter";
pub const OP_SOUND_REF_KEYS: &str = "`layers` (`preset`, `source`, `space`), `shots`, `reverbs`, `master` (presets: `formframe tool preset sound`)";
pub const OP_SOUND_AGENTS_GOAL: &str = "편집";
pub const OP_SOUND_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Procedural sound: synthesises layers (oscillators, noise, dust, glottal voice, modal impacts; filters, formants, drive, delays, reverb sends), places voices in time (at_s, shot events, seq) and space (distance gain, propagation delay with Doppler, air absorption, pan; listener = the shot camera), mixes through a lookahead limiter and writes a 16-bit PCM stereo WAV; returns loudness, spectrum and silence measurements. Sound time 0 = the first rendered video frame of a shot plus its offset_s.",
    ),
    required: &["op", "layers"],
    properties: &[
        FieldSpec {
            name: "async",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Queue on the daemon and reply at once with job_id; poll job-status or job-wait.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_run",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("true: render and measure, write nothing."),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Length of the WAV in seconds. Default: the largest shots[k].offset_s + frames / fps of a trajectory; without trajectories the end of the last voice.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "layers",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Layers summed into the mix; each sets a sound, one trigger and its space.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("sound_layer"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "master",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Mix bus gain, loudness target and limiter"),
                description: Some(
                    "Mix bus: sum of layers and reverb returns -> gain_db -> target_lufs scaling -> limiter.",
                ),
                properties: &[
                    FieldSpec {
                        name: "gain_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Master gain in dB."),
                            default: Some(ConstVal::Num(0.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "limiter_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Lookahead sample-peak limiter ceiling in dBFS; null turns the limiter off.",
                            ),
                            default: Some(ConstVal::Num(-1.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lookahead_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Limiter lookahead (gain ramp) in seconds."),
                            default: Some(ConstVal::Num(0.0015)),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "release_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Limiter gain recovery time constant in seconds."),
                            default: Some(ConstVal::Num(0.05)),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "target_lufs",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Mix loudness target (LUFS) before limiter"),
                            description: Some(
                                "Integrated loudness (BS.1770, LUFS) the mix is scaled to before the limiter: pass 1 measures, pass 2 applies; default none.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meter",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Measurement rows of the result."),
                properties: &[
                    FieldSpec {
                        name: "bands_hz",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            title: Some("Band edges (Hz) for meter energy columns"),
                            description: Some(
                                "Increasing band edges in Hz; each meter row carries the dB energy (mean square, 2048-point Hann FFT of the mid signal) below the first edge, between edges and above the last edge (columns b<edge> named by the upper edge, then bhi).",
                            ),
                            default: Some(ConstVal::Arr(&[
                                ConstVal::Num(60.0),
                                ConstVal::Num(250.0),
                                ConstVal::Num(2000.0),
                                ConstVal::Num(6000.0),
                            ])),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "hop_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Meter row length in seconds; default max(0.25, duration_s / 32) rounded to 0.05.",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "max_event_rows",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "By default list all triggered events. A row limit counts remaining events in events_omitted.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "per_layer",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            title: Some("Add a LUFS column per layer to the meter"),
                            description: Some(
                                "Adds one momentary-loudness (LUFS) column per layer, in layers order, after the band columns.",
                            ),
                            default: Some(ConstVal::Bool(false)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "silence_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Momentary LUFS below which audio is silent"),
                            description: Some(
                                "A stretch is silent while the momentary loudness (LUFS, 400 ms window centred on each sample) is below this.",
                            ),
                            default: Some(ConstVal::Num(-60.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "silence_min_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Shortest silent stretch listed in silence_s, seconds.",
                            ),
                            default: Some(ConstVal::Num(0.25)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("sound")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("WAV file to write; required unless dry_run."),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_json",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Also save the result JSON to this path (not inside a batch)."),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reverbs",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Named reverb buses fed by layers[].sends."),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ref_name: Some("sound_reverb"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sample_rate",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Samples per second of the WAV (edit and shot resample audio to 48000).",
                ),
                default: Some(ConstVal::Num(48000.0)),
                minimum: Some(8000.0),
                maximum: Some(192000.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "seed",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Noise seed, hashed per layer and voice"),
                description: Some(
                    "Random seed; each voice's generators derive from hash(seed, layer id, voice index), so editing one layer keeps every other layer's noise.",
                ),
                default: Some(ConstVal::Num(1.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shots",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Shot tracks: events, actor paths, camera"),
                description: Some(
                    "Shot tracks the layers bind to (events for on, actor positions for follow and per-voice signals, the camera as listener).",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("sound_shot"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_REFERENCE_REF_GROUP: RefGroup = RefGroup::C;
pub const OP_REFERENCE_REF_DESC: &str =
    "Extract key reference frames and PTS timestamps from source video";
pub const OP_REFERENCE_REF_KEYS: &str = "`video`, `frames`, `columns`, `size`";
pub const OP_REFERENCE_AGENTS_GOAL: &str = "영상 복원";
pub const OP_REFERENCE_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Extract reference frames and timestamps from a source video."),
    required: &["op", "video", "output"],
    properties: &[
        FieldSpec {
            name: "async",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Queue on the daemon and reply at once with job_id; poll job-status or job-wait.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "columns",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Tiles per sheet row; default 4, capped at frame count."),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_run",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Validate and plan only (status planned, cost); nothing runs or is written.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Video frame indices to tile, increasing. Default 12 evenly spaced frames.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("reference")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("PNG path the contact sheet of tiles is written to."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_json",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Also save the result JSON to this path (not inside a batch)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Square tile side per frame, px"),
                description: Some(
                    "Side in px of each square tile (the video is scaled and letterboxed into size x size), minimum 32 subject to working memory and PNG dimensions, default 192.",
                ),
                minimum: Some(32.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Source video decoded by ffmpeg into the tiles."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_OVERLAY_REF_GROUP: RefGroup = RefGroup::C;
pub const OP_OVERLAY_REF_DESC: &str = "Render 2D keypoint detection overlay contact sheet";
pub const OP_OVERLAY_REF_KEYS: &str =
    "`video`, `views2d`, `edges`, `source_size`, `frames`, `min_confidence`";
pub const OP_OVERLAY_AGENTS_GOAL: &str = "영상 복원";
pub const OP_OVERLAY_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Overlay 2D keypoint detections on a video contact sheet."),
    required: &["op", "video", "output", "views2d", "edges", "source_size"],
    properties: &[
        FieldSpec {
            name: "async",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Queue on the daemon and reply at once with job_id; poll job-status or job-wait.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "columns",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Tiles per contact-sheet row; default 4."),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "detection_pass",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("NPZ detection pass to read, by index; default 0."),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_run",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Validate and plan only (status planned, cost); nothing runs or is written.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "edges",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Joint-name pairs drawn as bone lines on each tile."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(2),
                    max_items: Some(2),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Video frame indices to tile, increasing. Omit = 12 evenly spaced frames.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joint_names",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Names of the .npz landmarks in order; omit = MediaPipe 33. Names edges refer to.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_confidence",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Drops .npz landmarks with lower visibility (not drawn)."),
                default: Some(ConstVal::Num(0.3)),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("overlay")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("PNG path for the contact sheet of overlaid frame tiles."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_json",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Also save the result JSON to this path (not inside a batch)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Square tile side in pixels, minimum 32, default 192. Subject to working memory and PNG dimensions.",
                ),
                minimum: Some(32.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_size",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Pixel size the 2D joints were measured on"),
                description: Some(
                    "[width, height] in px of the image the views2d 2D joint coordinates were measured on; scaled by size / max(width, height) and centred.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Reference video whose frames are tiled and drawn over."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "views2d",
            schema: SchemaSpec {
                description: Some(
                    "2D joint track drawn on the frames. Inline track or .npz/JSON path; per-joint frame count must equal the video's.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "path to a views .json manifest, or to one .npz track when cameras has one panel",
                        ),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("views_2d"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        description: Some("one panel's track when cameras has a single panel"),
                        ref_name: Some("track_2d_doc"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_EDIT_EVENT_AUDIO: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Trigger-bound SFX mixer mapping shot events_out / inline events to delayed audio samples.",
    ),
    properties: &[
        FieldSpec {
            name: "events",
            schema: SchemaSpec {
                description: Some(
                    "Events to voice, on the edit timeline: JSON path, rows, or marks table.",
                ),
                ref_name: Some("edit_events_source"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "only_kind",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Event kind that plays sounds: enter, exit or all; a sound's own wins.",
                ),
                default: Some(ConstVal::Str("enter")),
                enum_vals: Some(&[
                    ConstVal::Str("enter"),
                    ConstVal::Str("exit"),
                    ConstVal::Str("all"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sounds",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Sound per trigger or trigger:kind key"),
                description: Some(
                    "Key \"<trigger>\" plays on events of that trigger whose kind passes only_kind (the sound's own only_kind first, then event_audio.only_kind, default enter); key \"<trigger>:<kind>\" plays on that kind only and wins over the plain key.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ref_name: Some("edit_event_sound"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Schema(&SchemaSpec {
        ref_name: Some("edit_event_sound"),
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_EDIT_EVENT_SOUND: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("string"),
            min_length: Some(1),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["audio"],
            properties: &[
                FieldSpec {
                    name: "audio",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some("Audio file played at each matching event."),
                        min_length: Some(1),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "delay_s",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        title: Some("Seconds added to the event time for the sound"),
                        description: Some(
                            "Seconds added to the event time on the output timeline, any finite value; a result before 0 s plays at 0 s (listed in adjusted).",
                        ),
                        default: Some(ConstVal::Num(0.0)),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "only_kind",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "Event kind this sound plays on, in place of event_audio.only_kind for this sound. A sounds key \"<trigger>:<kind>\" plays on that kind whatever the filter.",
                        ),
                        enum_vals: Some(&[
                            ConstVal::Str("enter"),
                            ConstVal::Str("exit"),
                            ConstVal::Str("all"),
                        ]),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "trim",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some(
                            "[start, end] seconds of the source audio to play; omitted = whole file.",
                        ),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(2),
                        max_items: Some(2),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "volume",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Linear gain multiplier on this sound; 1 = unchanged."),
                        default: Some(ConstVal::Num(1.0)),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_EDIT_EVENTS_SOURCE: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("string"),
            min_length: Some(1),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("array"),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec {
                        name: "actor",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some("Not read by edit."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "distance",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Not read by edit"),
                            description: Some(
                                "Distance in metres between pos and trigger_pos at the event (a shot events record).",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "event",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some(
                                "Event name when trigger_id is absent; matched to sound keys.",
                            ),
                            min_length: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Event frame from shot frame 0; used as frame / fps without video_s or time_s.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "id",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some("Event name when trigger_id and event are absent."),
                            min_length: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "kind",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some(
                                "enter or exit; a 'name:kind' sound wins, else only_kind (default enter) filters.",
                            ),
                            enum_vals: Some(&[ConstVal::Str("enter"), ConstVal::Str("exit")]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "name",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some(
                                "Event name when trigger_id, event and id are absent.",
                            ),
                            min_length: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "pos",
                        schema: SchemaSpec {
                            description: Some(
                                "World point in metres sampled on the actor at the event (a shot events record).",
                            ),
                            ref_name: Some("shot_vector"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "time_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Event time, seconds from the shot's frame 0; used when video_s is absent.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "trigger_id",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some(
                                "Event name matched to event_audio sound keys. First of trigger_id, event, id, name is used.",
                            ),
                            min_length: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "trigger_pos",
                        schema: SchemaSpec {
                            description: Some(
                                "The trigger's pos, world metres (a shot events record).",
                            ),
                            ref_name: Some("shot_vector"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "video_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Event time inside the rendered video, s"),
                            description: Some(
                                "Seconds inside the rendered video (shot events_out; negative for an event before the shot's start_frame). Used before time_s, then frame / fps; time_s and frame count from frame 0 of the shot. Clip events (clips[].events) are placed relative to the clip's trim. Dropped and listed in adjusted: an event outside the clip's trim (outside_clip_trim), an event_audio.events event before 0 s (before_video_start) or one at or after the timeline end (after_timeline_end). An event that delay_s moves before 0 s plays at 0 s (before_timeline_start).",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            description: Some(
                "A marks table (a shot result.marks, e.g. \"@shot.result.marks\"): each row with video_s becomes an event {name, video_s}.",
            ),
            required: &["cols", "rows"],
            properties: &[
                FieldSpec {
                    name: "cols",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some("Column names; need name and video_s (or s)."),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("string"),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "fps",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Frames per second of the shot."),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "rows",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some(
                            "Rows in cols order; rows without a name or numeric time are skipped.",
                        ),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Free-form row in cols order: name first, then its frame and video_s (or s).",
                            ),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "window",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some("Rendered output frames [start, end]; null = open."),
                        items: Some(&SchemaSpec {
                            one_of: &[
                                SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                },
                                SchemaSpec {
                                    ty: TypeSpec::One("null"),
                                    ..SchemaSpec::EMPTY
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_BEAT_DETECT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "duration_s",
        "fps",
        "bpm",
        "beat_period_s",
        "confidence",
        "sample_rate",
        "beats_s",
        "beats_frames",
        "downbeats_s",
        "downbeats_frames",
        "onsets_s",
        "onsets_frames",
        "energy_peaks_s",
        "energy_peaks_frames",
    ],
    properties: &[
        FieldSpec {
            name: "beat_period_s",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                description: Some("null = no tempo found"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "beats_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "beats_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bpm",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                description: Some("null = no tempo found"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "confidence",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                description: Some("null = no tempo found"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "downbeats_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "downbeats_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "energy_peaks_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "energy_peaks_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "onsets_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "onsets_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sample_rate",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_EDIT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "output",
        "encoder",
        "width",
        "height",
        "fps",
        "duration_s",
        "clips",
        "audio_tracks",
    ],
    properties: &[
        FieldSpec {
            name: "audio",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "The output's audio. stream: the MP4 has an audio stream (false: video only); clip_audio: clips whose own audio is in it; tracks: audio_tracks placed (one starting at or after the timeline end is not); event_sounds: event sounds placed.",
                ),
                properties: &[
                    FieldSpec {
                        name: "clip_audio",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "event_sounds",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "stream",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "tracks",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "audio_meter",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Measurement of the written output's audio (decoded to 48 kHz stereo) with the sound op's meter: total {peak_db, lufs_i, lufs_max_m, rms_db, clip_n, centroid_hz}, meter_cols, meter rows (row length max(0.25, duration / 32) s on a 0.05 s grid; bands 60, 250, 2000, 6000 Hz), silence_s (below -60 LUFS for >= 0.25 s). dB to 0.1, Hz to 1, s to 0.01; dB floors at -120.",
                ),
                properties: &[
                    FieldSpec {
                        name: "meter",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("array"),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "meter_cols",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "silence_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("array"),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "total",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            properties: &[
                                FieldSpec {
                                    name: "centroid_hz",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "clip_n",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "lufs_i",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "lufs_max_m",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "peak_db",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "rms_db",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "audio_sources",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Audio that reaches the output mix, one row per input: from (request path: clips.<i>, audio_tracks.<k>, clips.<i>.events.<j>, event_audio.events.<j>), start_s (output timeline seconds), dur_s, volume (linear). Clip audio replaced by audio_tracks is absent. Present when the output has audio.",
                ),
                properties: &[
                    FieldSpec {
                        name: "cols",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rows",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Free-form row in cols order."),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "audio_tracks",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "audio_tracks entries in the request, placed or not (audio.tracks counts the placed ones).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip_starts_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Output-timeline second where each clip starts; for a clip with a transition this is the xfade offset.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clips",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "encoder",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "event_sfx",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "event_sounds",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Each placed event sound: trigger_id, time_s (seconds on the output video timeline, delay_s included) and audio (the file). Present with event_audio; event_sfx is its length.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec {
                            name: "audio",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "time_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "trigger_id",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "height",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "marks",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Marks inside clips[].events trims in clip order, then edit-level marks. Rows [name, s] use output seconds. audio_tracks[].start_s may name them. Edit-level names must not collide with clip marks. A table file is read when event_audio is given or a start_s names a mark.",
                ),
                properties: &[
                    FieldSpec {
                        name: "cols",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rows",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Free-form row in cols order."),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video_codec",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Codec of the output video stream: h264 for every H.264 encoder, else the encoder's codec (mpeg4); encoder names the ffmpeg encoder.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "width",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_OVERLAY: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["selected", "source_frames", "motion_peaks"],
    properties: &[
        FieldSpec {
            name: "motion_peaks",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "RGB mean absolute change peaks above 0.1, separated by at least 0.10 s, strongest first.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "selected",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_REFERENCE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["selected", "source_frames", "motion_peaks"],
    properties: &[
        FieldSpec {
            name: "motion_peaks",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "RGB mean absolute change peaks above 0.1, separated by at least 0.10 s, strongest first.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "selected",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_SOUND: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Measurements of the mix: dB to 0.1, Hz to 1, s to 0.01; every dB value floors at -120 (silence). Keys after total, layers and meter appear only when non-empty.",
    ),
    properties: &[
        FieldSpec {
            name: "breaks_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Times where a follow layer's propagation delay jumped (camera cut or radial speed >= 0.9 c).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "event_cols",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("layer, t_s, src (event name), vel, dist_m, peak_db."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "events",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("One row per triggered voice, up to meter.max_event_rows."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    description: Some("Free-form row in the matching *_cols order."),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "events_omitted",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "layer_cols",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "id, voices, peak_db, lufs_i, lufs_max_m, centroid_hz, first_s, last_s, gain_applied_db, delay_s ([min, max] propagation delay).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "layers",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "One row per layer, measured after space, before sends, master and limiter.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    description: Some("Free-form row in the matching *_cols order."),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meter",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Dense rows every meter.hop_s, in meter_cols order."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meter_cols",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "t_s (row start), lufs_m (largest momentary loudness of the 400 ms windows centred in the row; parts of a window outside the sound count as silence), peak_db, centroid_hz, then the band columns b<edge> .. bhi (dB of the mean square in each band), then per_layer columns.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "modal",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    description: Some(
                        "Free-form: [layer, part, [first 3 mode hz], [their T60 s]].",
                    ),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "occlusion",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Only for layers with occluders. Counts control blocks per rendered voice, including quiet blocks. Overlapping voices count separately. Times are zero-based output sample indices at the start of the first and last blocked blocks. Loss and cutoff are direct path targets before gain ramps, separate from air and distance. Null times mean no blocking, null cutoff means no blocking filter.",
                ),
                properties: &[
                    FieldSpec {
                        name: "block_samples",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("Control block length in samples."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "cols",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "layer, tested_blocks, blocked_blocks, missing_blocks, first_blocked_sample, last_blocked_sample, max_boxes, max_loss_db, min_lowpass_hz.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "method",
                        schema: SchemaSpec {
                            description: Some(
                                "Source-to-listener segment against open axis-aligned boxes.",
                            ),
                            const_val: Some(ConstVal::Str("segment_open_aabb")),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rows",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "One row per configured layer. Missing blocks have no source in the active shot.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Free-form row in cols order."),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "silence_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[start_s, end_s] stretches where the momentary loudness (400 ms window centred on each sample) stays below meter.silence_db for at least meter.silence_min_s.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sr",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Sample rate in Hz."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "total",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Master after the limiter: peak_db (sample peak, dBFS), lufs_i (BS.1770 integrated, gated -70 / -10), lufs_max_m (largest 400 ms momentary), rms_db (mean square over both channels, dBFS), clip_n (samples beyond full scale), gr_max_db and gr_s (largest limiter gain reduction in dB, seconds with any), centroid_hz (power-weighted mean frequency of the mid signal).",
                ),
                properties: &[
                    FieldSpec {
                        name: "centroid_hz",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "clip_n",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "gr_max_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "gr_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lufs_i",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lufs_max_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "peak_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rms_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_ENV: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("object"),
            description: Some(
                "Envelope in seconds: linear attack a, hold h, exponential decay d down to the sustain level s (linear amplitude), release r starting at the voice length; d and r are times to fall 60 dB; with s 0 it ends after a + h + d.",
            ),
            properties: &[
                FieldSpec {
                    name: "a",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Attack, seconds."),
                        default: Some(ConstVal::Num(0.005)),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "d",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Decay, seconds to fall 60 dB."),
                        default: Some(ConstVal::Num(0.0)),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "h",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Hold, seconds."),
                        default: Some(ConstVal::Num(0.0)),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "r",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Release, seconds to fall 60 dB."),
                        default: Some(ConstVal::Num(0.05)),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "s",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Sustain level, linear amplitude."),
                        default: Some(ConstVal::Num(1.0)),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some(
                "Keys [[t_s, db], ..] in voice-local seconds: gain in dB, linear in dB between keys, held before the first key; the envelope ends at the last key.",
            ),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            }),
            min_items: Some(1),
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_FX: SchemaSpec = SchemaSpec {
    description: Some("One effect: an object with exactly one key."),
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["lpf"],
            properties: &[FieldSpec {
                name: "lpf",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Low-pass filter: removes content above hz"),
                    description: Some(
                        "TPT state-variable filter (bilinear, prewarped at hz; 12 dB/octave): lpf, hpf, bpf (0 dB at hz), notch, peak (adds db at hz). hz at or above 0.49 sample_rate is clamped and listed in adjusted.",
                    ),
                    required: &["hz"],
                    properties: &[
                        FieldSpec {
                            name: "db",
                            schema: SchemaSpec {
                                description: Some("peak: gain at hz in dB."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hz",
                            schema: SchemaSpec {
                                description: Some("Corner or centre frequency in Hz."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "q",
                            schema: SchemaSpec {
                                description: Some("Quality factor; default 0.7071 (Butterworth)."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["hpf"],
            properties: &[FieldSpec {
                name: "hpf",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("High-pass filter: removes content below hz"),
                    description: Some(
                        "TPT state-variable filter (bilinear, prewarped at hz; 12 dB/octave): lpf, hpf, bpf (0 dB at hz), notch, peak (adds db at hz). hz at or above 0.49 sample_rate is clamped and listed in adjusted.",
                    ),
                    required: &["hz"],
                    properties: &[
                        FieldSpec {
                            name: "db",
                            schema: SchemaSpec {
                                description: Some("peak: gain at hz in dB."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hz",
                            schema: SchemaSpec {
                                description: Some("Corner or centre frequency in Hz."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "q",
                            schema: SchemaSpec {
                                description: Some("Quality factor; default 0.7071 (Butterworth)."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["bpf"],
            properties: &[FieldSpec {
                name: "bpf",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Band-pass filter: keeps a band around hz"),
                    description: Some(
                        "TPT state-variable filter (bilinear, prewarped at hz; 12 dB/octave): lpf, hpf, bpf (0 dB at hz), notch, peak (adds db at hz). hz at or above 0.49 sample_rate is clamped and listed in adjusted.",
                    ),
                    required: &["hz"],
                    properties: &[
                        FieldSpec {
                            name: "db",
                            schema: SchemaSpec {
                                description: Some("peak: gain at hz in dB."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hz",
                            schema: SchemaSpec {
                                description: Some("Corner or centre frequency in Hz."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "q",
                            schema: SchemaSpec {
                                description: Some("Quality factor; default 0.7071 (Butterworth)."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["notch"],
            properties: &[FieldSpec {
                name: "notch",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Notch filter: removes a band around hz"),
                    description: Some(
                        "TPT state-variable filter (bilinear, prewarped at hz; 12 dB/octave): lpf, hpf, bpf (0 dB at hz), notch, peak (adds db at hz). hz at or above 0.49 sample_rate is clamped and listed in adjusted.",
                    ),
                    required: &["hz"],
                    properties: &[
                        FieldSpec {
                            name: "db",
                            schema: SchemaSpec {
                                description: Some("peak: gain at hz in dB."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hz",
                            schema: SchemaSpec {
                                description: Some("Corner or centre frequency in Hz."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "q",
                            schema: SchemaSpec {
                                description: Some("Quality factor; default 0.7071 (Butterworth)."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["peak"],
            properties: &[FieldSpec {
                name: "peak",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Peak EQ: adds db of gain at hz"),
                    description: Some(
                        "TPT state-variable filter (bilinear, prewarped at hz; 12 dB/octave): lpf, hpf, bpf (0 dB at hz), notch, peak (adds db at hz). hz at or above 0.49 sample_rate is clamped and listed in adjusted.",
                    ),
                    required: &["hz"],
                    properties: &[
                        FieldSpec {
                            name: "db",
                            schema: SchemaSpec {
                                description: Some("peak: gain at hz in dB."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hz",
                            schema: SchemaSpec {
                                description: Some("Corner or centre frequency in Hz."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "q",
                            schema: SchemaSpec {
                                description: Some("Quality factor; default 0.7071 (Butterworth)."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["lp1"],
            properties: &[FieldSpec {
                name: "lp1",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some("One-pole low-pass (6 dB/octave)."),
                    required: &["hz"],
                    properties: &[FieldSpec {
                        name: "hz",
                        schema: SchemaSpec {
                            description: Some("Corner in Hz."),
                            ref_name: Some("sound_param"),
                            ..SchemaSpec::EMPTY
                        },
                    }],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["hp1"],
            properties: &[FieldSpec {
                name: "hp1",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some("One-pole high-pass (6 dB/octave)."),
                    required: &["hz"],
                    properties: &[FieldSpec {
                        name: "hz",
                        schema: SchemaSpec {
                            description: Some("Corner in Hz."),
                            ref_name: Some("sound_param"),
                            ..SchemaSpec::EMPTY
                        },
                    }],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["comb"],
            properties: &[FieldSpec {
                name: "comb",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Comb resonance at hz, like a pipe or tube"),
                    description: Some(
                        "Feedback comb with a low-pass in the loop (pipe and tube resonance); give hz or delay_s.",
                    ),
                    properties: &[
                        FieldSpec {
                            name: "damp_hz",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Low-pass corner inside the loop in Hz."),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "delay_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Loop delay in seconds."),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "feedback",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Loop gain (|feedback| < 1 decays)."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hz",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Resonance in Hz (loop delay 1 / hz)."),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["allpass"],
            properties: &[FieldSpec {
                name: "allpass",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some("Schroeder all-pass (diffusion)."),
                    required: &["delay_s"],
                    properties: &[
                        FieldSpec {
                            name: "delay_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Delay in seconds."),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "g",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("All-pass gain."),
                                default: Some(ConstVal::Num(0.5)),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["delay"],
            properties: &[FieldSpec {
                name: "delay",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Echo with damped feedback, mixed with dry"),
                    description: Some(
                        "Echo: ring-buffer delay with a low-pass in the feedback path, mixed with the dry signal.",
                    ),
                    required: &["s"],
                    properties: &[
                        FieldSpec {
                            name: "feedback",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Feedback gain."),
                                default: Some(ConstVal::Num(0.0)),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hz",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Feedback low-pass corner in Hz."),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mix",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Wet fraction 0..1."),
                                default: Some(ConstVal::Num(0.5)),
                                minimum: Some(0.0),
                                maximum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Delay time in seconds."),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["reflect"],
            properties: &[FieldSpec {
                name: "reflect",
                schema: SchemaSpec {
                    ty: TypeSpec::One("array"),
                    description: Some(
                        "Discrete reflections (walls, slapback) added to the signal.",
                    ),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("object"),
                        properties: &[
                            FieldSpec {
                                name: "delay_s",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Reflection delay in seconds, instead of dist_m.",
                                    ),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "dist_m",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Distance to the reflecting surface in metres: delay 2 dist_m / speed of sound.",
                                    ),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "gain_db",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Reflection gain in dB."),
                                    default: Some(ConstVal::Num(0.0)),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "lp_hz",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Low-pass on the reflection in Hz."),
                                    exclusive_minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                        ],
                        additional_properties: AddlProps::Closed,
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(1),
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["drive"],
            properties: &[FieldSpec {
                name: "drive",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Distortion: db input gain into a saturator"),
                    description: Some(
                        "Saturation of x 10^(db/20): soft = Pade tanh x(27 + x^2) / (27 + 9 x^2) limited to |x| <= 3, hard = clip at 1, fold = triangle fold.",
                    ),
                    properties: &[
                        FieldSpec {
                            name: "db",
                            schema: SchemaSpec {
                                description: Some("Input gain in dB."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mix",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Wet fraction 0..1."),
                                default: Some(ConstVal::Num(1.0)),
                                minimum: Some(0.0),
                                maximum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "shape",
                            schema: SchemaSpec {
                                description: Some(
                                    "soft rounds peaks (tanh-like); hard clips at 1; fold mirrors overs back.",
                                ),
                                default: Some(ConstVal::Str("soft")),
                                enum_vals: Some(&[
                                    ConstVal::Str("soft"),
                                    ConstVal::Str("hard"),
                                    ConstVal::Str("fold"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["formant"],
            properties: &[FieldSpec {
                name: "formant",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some(
                        "Vocal tract: n parallel band-passes (unity peak). Neutral tube closed at the glottis F_k = (2k - 1) c / (4 tract_m); open sets F1 300..750 Hz and front F2 900..2200 Hz, both scaled by 0.17 / tract_m; F3.. neutral; bandwidths 60, 90, 120, 150, 200 Hz x bw_scale.",
                    ),
                    properties: &[
                        FieldSpec {
                            name: "bw_scale",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Multiplier of every formant bandwidth."),
                                default: Some(ConstVal::Num(1.0)),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "formants",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "[[hz, bandwidth_hz], ..]: explicit formants, replacing tract_m, open and front.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    min_items: Some(2),
                                    max_items: Some(2),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "front",
                            schema: SchemaSpec {
                                description: Some("Tongue front 0..1 (raises F2); default 0.5."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "n",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("Number of formants."),
                                default: Some(ConstVal::Num(5.0)),
                                minimum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "open",
                            schema: SchemaSpec {
                                description: Some(
                                    "Jaw/mouth opening 0..1 (raises F1); default 0.5.",
                                ),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "tract_m",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Vocal tract length in metres (adult male 0.17, female 0.145, large felid ~0.35).",
                                ),
                                default: Some(ConstVal::Num(0.17)),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["gain"],
            properties: &[FieldSpec {
                name: "gain",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some("Level change in dB at this point in the chain."),
                    required: &["db"],
                    properties: &[FieldSpec {
                        name: "db",
                        schema: SchemaSpec {
                            description: Some("Gain in dB."),
                            ref_name: Some("sound_param"),
                            ..SchemaSpec::EMPTY
                        },
                    }],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["modal"],
            properties: &[FieldSpec {
                name: "modal",
                schema: SchemaSpec {
                    title: Some("Rings decaying physical modes from the input"),
                    ref_name: Some("sound_modal"),
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_LAYER: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "One sound source. Signal order: parts summed -> chain -> velocity x gain_db x duck -> space (delay, air absorption, distance gain) -> pan / width -> mix; sends tap after air absorption, before the distance gain.",
    ),
    required: &["id"],
    properties: &[
        FieldSpec {
            name: "at_s",
            schema: SchemaSpec {
                description: Some("Voice start time(s), seconds on the sound timeline."),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("number"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(1),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "chain",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Effects on the summed parts, in order."),
                items: Some(&SchemaSpec {
                    ref_name: Some("sound_fx"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duck",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Sidechain: cut gain while by-layers are loud"),
                description: Some(
                    "Sidechain ducking: the layer's gain falls by depth_db while the 10 ms RMS of the by layers' sum is above threshold_db.",
                ),
                required: &["by"],
                properties: &[
                    FieldSpec {
                        name: "attack_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Gain fall time constant, seconds."),
                            default: Some(ConstVal::Num(0.005)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "by",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some("Layer ids whose sum drives the ducking."),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "depth_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Gain reduction in dB while ducked."),
                            default: Some(ConstVal::Num(9.0)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "release_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Gain recovery time constant, seconds."),
                            default: Some(ConstVal::Num(0.25)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "threshold_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "10 ms RMS of the by sum, dBFS, above which the layer ducks.",
                            ),
                            default: Some(ConstVal::Num(-40.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "env",
            schema: SchemaSpec {
                description: Some("Envelope of the inline part main."),
                ref_name: Some("sound_env"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "follow",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Actor whose path drives position and signals"),
                description: Some(
                    "Actor label in the shots' trajectories: the layer's continuous position (space) and its continuous signals speed, distance, radial_speed, height, throttle.",
                ),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gain_db",
            schema: SchemaSpec {
                description: Some("Layer gain in dB; default 0."),
                ref_name: Some("sound_param"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Unique layer name (duck.by, result rows)."),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "impact_ref_ns",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Bind material impacts at this reference impulse in N s"),
                description: Some(
                    "From shots[].events impacts, expand to metal, wood, stone and glass layers. Voice gain is sqrt(min(1,impulse_ns/impact_ref_ns)). Replaces source, preset and trigger.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "length_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Voice length in s; release starts there"),
                description: Some(
                    "Voice length in seconds (the release starts there); default: at_s voices run to their envelope end or the end of the sound, seq voices the step length.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "level",
            schema: SchemaSpec {
                title: Some("Normalise layer to a LUFS or peak target"),
                description: Some(
                    "Scale the layer to a measured level (after space): pass 1 measures, pass 2 applies; the gain is reported as gain_applied_db.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        required: &["lufs"],
                        properties: &[FieldSpec {
                            name: "lufs",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Integrated loudness (BS.1770) in LUFS."),
                                ..SchemaSpec::EMPTY
                            },
                        }],
                        additional_properties: AddlProps::Closed,
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        required: &["peak_db"],
                        properties: &[FieldSpec {
                            name: "peak_db",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Sample peak in dBFS."),
                                ..SchemaSpec::EMPTY
                            },
                        }],
                        additional_properties: AddlProps::Closed,
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "on",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Event trigger: one voice per matching event"),
                description: Some(
                    "One voice per matching event row of the shots' events and vfx_triggers, at the event time.",
                ),
                required: &["match"],
                properties: &[
                    FieldSpec {
                        name: "delay_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Seconds added to each event time."),
                            default: Some(ConstVal::Num(0.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "kind",
                        schema: SchemaSpec {
                            description: Some(
                                "Event kind that starts a voice; rows without a kind always match.",
                            ),
                            default: Some(ConstVal::Str("enter")),
                            enum_vals: Some(&[
                                ConstVal::Str("enter"),
                                ConstVal::Str("exit"),
                                ConstVal::Str("all"),
                            ]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "match",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            title: Some("Glob over event names that start a voice"),
                            description: Some(
                                "Glob (* matches any run of characters) tested against each event row's name (trigger_id, event, id or name; vfx_triggers rows are named vfx.<index>).",
                            ),
                            min_length: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "shot",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Only events of shots[shot] (an index into shots); default every shot.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pan",
            schema: SchemaSpec {
                description: Some(
                    "Stereo position -1 (left) .. 1 (right), added to the spatial pan; equal-power law L = cos((p + 1) pi / 4), R = sin((p + 1) pi / 4); default 0.",
                ),
                ref_name: Some("sound_param"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "parts",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Named parts, summed."),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ref_name: Some("sound_part"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pitch_st",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Transpose of all layer Hz, in semitones"),
                description: Some(
                    "Transpose in semitones: every Hz value of the layer is multiplied by the ratio 2^(pitch_st / 12).",
                ),
                default: Some(ConstVal::Num(0.0)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "preset",
            schema: SchemaSpec {
                title: Some("Built-in layer preset; own fields override it"),
                description: Some(
                    "Built-in layer (tool preset sound <name>) under this layer's own fields, merged key by key: objects recurse, arrays and scalars replace.",
                ),
                ref_name: Some("sound_preset"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sends",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Reverb bus name (a key of reverbs) -> send level, a linear amplitude multiplier.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "seq",
            schema: SchemaSpec {
                title: Some("Note sequence starting voices at scale pitches"),
                ref_name: Some("sound_seq"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source",
            schema: SchemaSpec {
                description: Some(
                    "Inline single part named main (with the layer's chain applied after it).",
                ),
                ref_name: Some("sound_source"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "space",
            schema: SchemaSpec {
                title: Some("Spatialisation relative to the shot camera"),
                ref_name: Some("sound_space"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "time_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Stretch of envelope, key and T60 times"),
                description: Some(
                    "Multiplier of every envelope time, voice-local key time and modal T60 of the layer.",
                ),
                default: Some(ConstVal::Num(1.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "vary",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Uniform random offsets drawn per voice."),
                properties: &[
                    FieldSpec {
                        name: "gain_db",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Gain offset, +/- dB per voice."),
                            default: Some(ConstVal::Num(0.0)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "pitch_cents",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Pitch offset, +/- cents per voice."),
                            default: Some(ConstVal::Num(0.0)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "time_pct",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Envelope time change, +/- percent per voice."),
                            default: Some(ConstVal::Num(0.0)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "velocity",
            schema: SchemaSpec {
                description: Some("Linear amplitude multiplier per voice; default 1."),
                ref_name: Some("sound_param"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "width",
            schema: SchemaSpec {
                description: Some(
                    "Stereo width as a side-signal gain multiplier, 0 (mono) .. 2; default 1.",
                ),
                ref_name: Some("sound_param"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_MODAL: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Modal resonator: decaying sinusoidal modes y = b x + 2 r cos(w) y1 - r^2 y2 with r = exp(-1 / (tau sample_rate)), tau = 1 / (pi eta f), T60 = 6.908 tau. As a source it is struck once at the voice onset (mode amplitude ~ the voice's speed signal, 1 without one, x mode shape at strike x half-sine contact spectrum, contact time contact_ms x speed^-1/5); as a chain effect its input drives it (scrape, rolling). Modes at or above sample_rate / 2 are left out.",
    ),
    properties: &[
        FieldSpec {
            name: "aspect",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Plate side ratio b / a."),
                default: Some(ConstVal::Num(0.7)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "decay_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Mode 1 decay to -60 dB in seconds (sets the loss factor)."),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hz",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Lowest mode Hz, replacing the shape formula"),
                description: Some(
                    "Lowest mode frequency in Hz (bell: the prime); replaces the shape formula, ratios kept.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "material",
            schema: SchemaSpec {
                title: Some("Material: E/rho set pitch, eta sets decay"),
                description: Some(
                    "Named material (Young's modulus, density, loss factor, contact time) or its values.",
                ),
                one_of: &[
                    SchemaSpec {
                        enum_vals: Some(&[
                            ConstVal::Str("steel"),
                            ConstVal::Str("aluminium"),
                            ConstVal::Str("iron"),
                            ConstVal::Str("brass"),
                            ConstVal::Str("glass"),
                            ConstVal::Str("ceramic"),
                            ConstVal::Str("stone"),
                            ConstVal::Str("ice"),
                            ConstVal::Str("concrete"),
                            ConstVal::Str("wood"),
                            ConstVal::Str("plastic"),
                            ConstVal::Str("rubber"),
                        ]),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        required: &["E", "rho", "eta", "contact_ms"],
                        properties: &[
                            FieldSpec {
                                name: "E",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Young's modulus, Pa."),
                                    exclusive_minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "contact_ms",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Contact time in ms at an impact speed of 1 m/s.",
                                    ),
                                    exclusive_minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "eta",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Loss factor: mode decay tau = 1 / (pi eta f).",
                                    ),
                                    exclusive_minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "rho",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Density, kg/m3."),
                                    exclusive_minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                        ],
                        additional_properties: AddlProps::Closed,
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_t60_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Longest mode decay to -60 dB, seconds."),
                default: Some(ConstVal::Num(4.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "modes",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[[hz, t60_s, amplitude], ..]: explicit modes, replacing shape, material and size.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(3),
                    max_items: Some(3),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "n",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Number of modes from the shape formula."),
                default: Some(ConstVal::Num(16.0)),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shape",
            schema: SchemaSpec {
                title: Some("Body type: sets mode frequency ratios"),
                description: Some(
                    "bar: free-free Euler-Bernoulli beam, f1 = 4.730^2 / (2 pi) thickness_m / size_m^2 sqrt(E / (12 rho)); plate: simply supported size_m x aspect size_m, f_mn = (pi / 2)((m/a)^2 + (n/b)^2) sqrt(D / (rho h)); membrane: Bessel ratios (at most 24 modes); bell: church-bell partial ratios 0.5, 1, 1.2, 1.5, 2, 2.5, 2.67, 3 (at most 8 modes, hum = hz / 2); string: harmonics.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("bar"),
                    ConstVal::Str("plate"),
                    ConstVal::Str("membrane"),
                    ConstVal::Str("bell"),
                    ConstVal::Str("string"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "size_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Body size in m; larger = lower pitch"),
                description: Some(
                    "Size in metres: bar and string length, plate edge a (membrane and bell take mode 1 from the plate formula unless hz).",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "strike",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Strike point; mode amplitudes = shape there"),
                description: Some(
                    "Strike point (x, y) as fractions of the size: each mode's amplitude is its mode shape there.",
                ),
                default: Some(ConstVal::Arr(&[ConstVal::Num(0.37), ConstVal::Num(0.41)])),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    maximum: Some(1.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thickness_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Thickness in metres; default size_m / 20."),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_PARAM: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("number"),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some(
                "Keys [[t_s, value], ..] with increasing t_s: timeline seconds for voices without a trigger, voice-local seconds for triggered voices; linear between keys (log2 for fields ending hz), held outside.",
            ),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            }),
            min_items: Some(1),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            description: Some(
                "Binding: value = map(signal), piecewise linear (log2 of the value for fields ending hz), held outside, smoothed. A signal the layer does not have leaves the field's default and is listed in adjusted (signal_missing).",
            ),
            required: &["from", "map"],
            properties: &[
                FieldSpec {
                    name: "from",
                    schema: SchemaSpec {
                        description: Some(
                            "Signal. Continuous (needs follow): speed m/s, distance m to the listener, radial_speed m/s (+ receding), height m, throttle (6-DOF flight), t s. Per voice (triggered): speed (the event's speed_mps, else its actor's root speed), distance, index (voice number from 0), rand (uniform 0..1), note_hz (seq), vel (seq).",
                        ),
                        enum_vals: Some(&[
                            ConstVal::Str("speed"),
                            ConstVal::Str("distance"),
                            ConstVal::Str("radial_speed"),
                            ConstVal::Str("height"),
                            ConstVal::Str("throttle"),
                            ConstVal::Str("t"),
                            ConstVal::Str("index"),
                            ConstVal::Str("rand"),
                            ConstVal::Str("note_hz"),
                            ConstVal::Str("vel"),
                        ]),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "map",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some("[[signal, value], ..] with increasing signal values."),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(2),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(1),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "smooth_s",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some(
                            "One-pole smoothing time of the mapped value in seconds.",
                        ),
                        default: Some(ConstVal::Num(0.05)),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_PART: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "One signal path of a layer: a source through its chain, shaped by env and gain_db.",
    ),
    properties: &[
        FieldSpec {
            name: "chain",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Effects in order."),
                items: Some(&SchemaSpec {
                    ref_name: Some("sound_fx"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "env",
            schema: SchemaSpec {
                description: Some(
                    "Gain envelope per voice: ADSR object or [t_s, dB] keys. Omitted = default ADSR.",
                ),
                ref_name: Some("sound_env"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gain_db",
            schema: SchemaSpec {
                description: Some("Part gain in dB; default 0."),
                ref_name: Some("sound_param"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source",
            schema: SchemaSpec {
                title: Some("Signal generator of this part"),
                ref_name: Some("sound_source"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "stereo",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("noise and dust run as independent left and right signals."),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_PRESET: SchemaSpec = SchemaSpec {
    description: Some(
        "Built-in sound layers named by physical phenomenon; tool preset sound <name> shows each layer and the physics behind its values.",
    ),
    enum_vals: Some(&[
        ConstVal::Str("impact"),
        ConstVal::Str("impact_wood"),
        ConstVal::Str("impact_stone"),
        ConstVal::Str("impact_glass"),
        ConstVal::Str("footstep"),
        ConstVal::Str("scrape"),
        ConstVal::Str("debris"),
        ConstVal::Str("body_fall"),
        ConstVal::Str("explosion"),
        ConstVal::Str("whoosh"),
        ConstVal::Str("wind"),
        ConstVal::Str("turbulent_jet"),
        ConstVal::Str("flutter_paper"),
        ConstVal::Str("flutter_cloth"),
        ConstVal::Str("engine_combustion"),
        ConstVal::Str("motor_whine"),
        ConstVal::Str("electric_hum"),
        ConstVal::Str("fire"),
        ConstVal::Str("rain"),
        ConstVal::Str("bubbles"),
        ConstVal::Str("room_tone"),
        ConstVal::Str("rumble"),
        ConstVal::Str("voice_roar"),
        ConstVal::Str("voice_growl"),
        ConstVal::Str("voice_snarl"),
        ConstVal::Str("voice_hiss"),
        ConstVal::Str("voice_shout"),
        ConstVal::Str("voice_gasp"),
        ConstVal::Str("voice_grunt"),
        ConstVal::Str("drone"),
        ConstVal::Str("cluster_drone"),
        ConstVal::Str("pad"),
        ConstVal::Str("pulse"),
        ConstVal::Str("sub_drop"),
        ConstVal::Str("riser"),
        ConstVal::Str("swell"),
        ConstVal::Str("stinger"),
        ConstVal::Str("heartbeat"),
    ]),
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_REVERB: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Feedback delay network reverb (8 lines, Hadamard mixing, one-pole damping per line) fed by layers[].sends.",
    ),
    properties: &[
        FieldSpec {
            name: "absorption",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Mean wall absorption coefficient, for the Sabine default of rt60_s.",
                ),
                default: Some(ConstVal::Num(0.3)),
                exclusive_minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "damp_hz",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Low-pass corner in each delay line in Hz (highs decay faster)."),
                default: Some(ConstVal::Num(5000.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "predelay_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Delay before the reverb in seconds; default 0.3 size_m / c."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "return_db",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Return gain in dB."),
                default: Some(ConstVal::Num(0.0)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rt60_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Reverb decay time to -60 dB, seconds"),
                description: Some(
                    "Decay time to -60 dB in seconds; default Sabine 0.161 V / (S a) = 0.0268 size_m / absorption.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "size_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Room edge length in metres: sets the delay line lengths (2/3 size_m / c x 0.62 .. 1.37).",
                ),
                default: Some(ConstVal::Num(8.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "width",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Stereo width of the return as a side-signal gain multiplier."),
                default: Some(ConstVal::Num(1.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_SEQ: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Note sequence: each step x chord offset starts a voice with note_hz and vel; osc hz defaults to note_hz. note_hz = root x 2^((S[degree mod n] + 12 floor(degree / n)) / 12) with S the scale's semitones (12-TET, A4 = 440 Hz).",
    ),
    properties: &[
        FieldSpec {
            name: "bpm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Beats per minute."),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "chord",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Scale-degree offsets (whole numbers) added to each step's degree, one voice each.",
                ),
                default: Some(ConstVal::Arr(&[ConstVal::Num(0.0)])),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "loop_beats",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "The pattern repeats every loop_beats beats to the end of the sound; 0 = once.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "root",
            schema: SchemaSpec {
                description: Some(
                    "Root note: a note name with octave (A2, C#3, Eb4) or a frequency in Hz.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        min_length: Some(2),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("number"),
                        exclusive_minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "scale",
            schema: SchemaSpec {
                description: Some("Semitone set mapping scale degrees to pitch; default major."),
                enum_vals: Some(&[
                    ConstVal::Str("major"),
                    ConstVal::Str("minor"),
                    ConstVal::Str("harmonic_minor"),
                    ConstVal::Str("dorian"),
                    ConstVal::Str("phrygian"),
                    ConstVal::Str("lydian"),
                    ConstVal::Str("mixolydian"),
                    ConstVal::Str("locrian"),
                    ConstVal::Str("pentatonic_major"),
                    ConstVal::Str("pentatonic_minor"),
                    ConstVal::Str("whole_tone"),
                    ConstVal::Str("chromatic"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "steps",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Notes, one [beat, degree, beats, vel?] row each."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    description: Some(
                        "[beat, degree, beats, vel = 1]: start beat, scale degree (whole number, may be negative), length in beats, linear velocity.",
                    ),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(3),
                    max_items: Some(4),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_SHOT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "One shot's tracks. Its time 0 is its first rendered video frame, placed at offset_s on the sound timeline.",
    ),
    properties: &[
        FieldSpec {
            name: "events",
            schema: SchemaSpec {
                title: Some("Shot events_out or result.marks table"),
                description: Some(
                    "The shot's events_out (file path, rows, or {fps, start_frame, events}), or its result.marks table (each mark an event of its name at its video_s).",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        description: Some(
                            "A shot's result.marks table (in a batch \"@<step>.result.marks\"): one mark per row, its name first and its time in the video_s (or s) column, seconds from the shot's first rendered frame.",
                        ),
                        required: &["cols", "rows"],
                        properties: &[
                            FieldSpec {
                                name: "cols",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    description: Some(
                                        "Column names; needs name and video_s (or s).",
                                    ),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "fps",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Frames per second of the shot."),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "rows",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    description: Some(
                                        "Marks in cols order; rows lacking name or time are skipped.",
                                    ),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("array"),
                                        description: Some(
                                            "Free-form row in cols order: name first, then its frame and video_s (or s).",
                                        ),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "window",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    description: Some(
                                        "Rendered output frames [start, end]; null = open.",
                                    ),
                                    items: Some(&SchemaSpec {
                                        one_of: &[
                                            SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                ..SchemaSpec::EMPTY
                                            },
                                            SchemaSpec {
                                                ty: TypeSpec::One("null"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        ],
                                        ..SchemaSpec::EMPTY
                                    }),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                        ],
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        min_length: Some(1),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("object"),
                            description: Some(
                                "Free-form event row: name = first of trigger_id, event, id, name; time = video_s, else t_s, else time_s - start_frame / fps, else (frame - start_frame) / fps (seconds from the shot's first rendered frame); optional kind (enter, exit), actor (trajectory label), pos [x, y, z] in world metres, speed_mps.",
                            ),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        properties: &[
                            FieldSpec {
                                name: "events",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    description: Some(
                                        "Event rows, each a named sound trigger at its time.",
                                    ),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("object"),
                                        description: Some(
                                            "Free-form event row: name = first of trigger_id, event, id, name; time = video_s, else t_s, else time_s - start_frame / fps, else (frame - start_frame) / fps (seconds from the shot's first rendered frame); optional kind (enter, exit), actor (trajectory label), pos [x, y, z] in world metres, speed_mps.",
                                        ),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "fps",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Frames per second of the frame numbers."),
                                    exclusive_minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "start_frame",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("integer"),
                                    description: Some("First rendered frame (video time 0)."),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                        ],
                        additional_properties: AddlProps::Closed,
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Frame rate of the shot's frame numbers"),
                description: Some(
                    "Frames per second of this shot's frame numbers; default the trajectory's or the events document's fps.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "offset_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Sound-timeline second of the shot's first frame"),
                description: Some(
                    "Sound-timeline second where this shot's first rendered frame plays (an edit's clip_starts_s[k]).",
                ),
                default: Some(ConstVal::Num(0.0)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "start_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Frame that is video time 0"),
                description: Some(
                    "First rendered frame (video time 0); default the trajectory's first frame, else the events document's start_frame.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "trajectory",
            schema: SchemaSpec {
                title: Some("Shot trajectory_out: positions, listener, fps"),
                description: Some(
                    "The shot's trajectory_out (file path or document): actor positions (follow, per-voice signals), the camera as listener, fps and the first frame.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        min_length: Some(1),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        description: Some(
                            "A trajectory_out document as shot writes it (free-form: fps, frames[] rows with frame, time_s, actors.<label>.pos, camera.pos, camera.target, camera.up, camera.cut).",
                        ),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "vfx_triggers",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "The shot's result.vfx_triggers (e.g. @step.result.vfx_triggers).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some(
                        "Free-form: a shot result.vfx_triggers row; each of its fired_frames becomes an event named vfx.<index> with the row's kind.",
                    ),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_SOURCE: SchemaSpec = SchemaSpec {
    description: Some(
        "Signal generator of a part: one of osc (with its options), noise, dust, glottal, modal.",
    ),
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("object"),
            description: Some(
                "Oscillator (band-limited saw, square and pulse; table sine; naive triangle).",
            ),
            properties: &[
                FieldSpec {
                    name: "am",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("object"),
                        description: Some(
                            "Amplitude modulation: x (1 - depth (0.5 - 0.5 sin(2 pi hz t))).",
                        ),
                        properties: &[
                            FieldSpec {
                                name: "depth",
                                schema: SchemaSpec {
                                    description: Some("0 (none) .. 1 (full)."),
                                    ref_name: Some("sound_param"),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "hz",
                                schema: SchemaSpec {
                                    description: Some("Modulation rate in Hz."),
                                    ref_name: Some("sound_param"),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                        ],
                        additional_properties: AddlProps::Closed,
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "detune_cents",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        title: Some("Unison voices, one per detune entry, cents"),
                        description: Some(
                            "One unison voice per entry, detuned by that many cents; the voices are summed / sqrt(n).",
                        ),
                        default: Some(ConstVal::Arr(&[ConstVal::Num(0.0)])),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(1),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "duty",
                    schema: SchemaSpec {
                        description: Some("pulse: high fraction of the period, 0..1; default 0.5."),
                        ref_name: Some("sound_param"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "fm",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("object"),
                        description: Some(
                            "Phase modulation: sin(phase + index sin(modulator phase)).",
                        ),
                        properties: &[
                            FieldSpec {
                                name: "hz",
                                schema: SchemaSpec {
                                    description: Some(
                                        "Modulator frequency in Hz, instead of ratio.",
                                    ),
                                    ref_name: Some("sound_param"),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "index",
                                schema: SchemaSpec {
                                    description: Some("Modulation index in radians."),
                                    ref_name: Some("sound_param"),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "ratio",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Modulator frequency as a multiplier of hz."),
                                    exclusive_minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                        ],
                        additional_properties: AddlProps::Closed,
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "hz",
                    schema: SchemaSpec {
                        description: Some("Frequency in Hz; under seq default note_hz."),
                        ref_name: Some("sound_param"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "note",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        title: Some("Pitch as note name (e.g. C#3) instead of hz"),
                        description: Some(
                            "Frequency as a note name with octave (A4 = 440 Hz, 12-TET, e.g. C#3), instead of hz.",
                        ),
                        min_length: Some(2),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "osc",
                    schema: SchemaSpec {
                        description: Some(
                            "Oscillator waveform at hz or note. pulse is high for duty of each cycle (default 0.5).",
                        ),
                        enum_vals: Some(&[
                            ConstVal::Str("sine"),
                            ConstVal::Str("saw"),
                            ConstVal::Str("square"),
                            ConstVal::Str("triangle"),
                            ConstVal::Str("pulse"),
                        ]),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "spread",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some(
                            "Pans the unison voices across the stereo field, 0 (centre) .. 1; above 0 the part runs in stereo.",
                        ),
                        default: Some(ConstVal::Num(0.0)),
                        minimum: Some(0.0),
                        maximum: Some(1.0),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["noise"],
            properties: &[FieldSpec {
                name: "noise",
                schema: SchemaSpec {
                    description: Some(
                        "white: flat; pink: -3 dB per octave (power per Hz); brown: -6 dB per octave.",
                    ),
                    enum_vals: Some(&[
                        ConstVal::Str("white"),
                        ConstVal::Str("pink"),
                        ConstVal::Str("brown"),
                    ]),
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["dust"],
            properties: &[FieldSpec {
                name: "dust",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Random decaying impulses: crackle, drops"),
                    description: Some(
                        "Random impulses (crackle, drops, grains): probability density_hz / sample_rate per sample, amplitude 0.5..1 with random sign, each decaying through a one-pole with time constant decay_ms.",
                    ),
                    properties: &[
                        FieldSpec {
                            name: "color",
                            schema: SchemaSpec {
                                description: Some("Spectral tilt of the impulse train, as noise."),
                                default: Some(ConstVal::Str("white")),
                                enum_vals: Some(&[
                                    ConstVal::Str("white"),
                                    ConstVal::Str("pink"),
                                    ConstVal::Str("brown"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "decay_ms",
                            schema: SchemaSpec {
                                description: Some(
                                    "Impulse decay time constant in ms; default 1.0.",
                                ),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "density_hz",
                            schema: SchemaSpec {
                                description: Some("Mean impulses per second."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["glottal"],
            properties: &[FieldSpec {
                name: "glottal",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    title: Some("Vocal-fold pulse source at f0"),
                    description: Some(
                        "Vocal-fold source: band-limited pulse at f0 with open quotient oq, one-pole spectral tilt, per-period jitter and shimmer, period doubling and breath noise.",
                    ),
                    properties: &[
                        FieldSpec {
                            name: "breath",
                            schema: SchemaSpec {
                                title: Some("Open-phase breath noise, fraction of voice"),
                                description: Some(
                                    "White noise gated by the open phase, as a fraction of the voiced amplitude; default 0.",
                                ),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "f0",
                            schema: SchemaSpec {
                                description: Some("Fundamental in Hz."),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "jitter_pct",
                            schema: SchemaSpec {
                                description: Some(
                                    "Random period-to-period f0 deviation (standard deviation), percent; default 0.5.",
                                ),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "oq",
                            schema: SchemaSpec {
                                description: Some(
                                    "Open quotient: open fraction of each period, 0..1; default 0.6.",
                                ),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "shimmer_db",
                            schema: SchemaSpec {
                                description: Some(
                                    "Random period-to-period amplitude deviation, dB; default 0.3.",
                                ),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "sub",
                            schema: SchemaSpec {
                                title: Some("Period doubling: scales every 2nd period"),
                                description: Some(
                                    "Period doubling 0..1: every second period is scaled by 1 - sub (roughness at f0 / 2); default 0.",
                                ),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "tilt_hz",
                            schema: SchemaSpec {
                                description: Some(
                                    "Low-pass corner of the source spectrum in Hz; default 1500.",
                                ),
                                ref_name: Some("sound_param"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["modal"],
            properties: &[FieldSpec {
                name: "modal",
                schema: SchemaSpec {
                    title: Some("Decaying-mode resonator, struck or driven"),
                    ref_name: Some("sound_modal"),
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SOUND_SPACE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Spatial rendering, applied when the layer has a position (follow, an event pos, or distance_m). Listener = the active shot's camera: forward = target - pos, right = forward x up.",
    ),
    properties: &[
        FieldSpec {
            name: "air_k",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Air absorption low-pass constant; 0 = off"),
                description: Some(
                    "Air absorption: one-pole low-pass at air_k / sqrt(d) Hz with d in metres (fit of ISO 9613-1 at 20 C, 50 % RH); bypassed above 0.45 sample_rate; 0 = off.",
                ),
                default: Some(ConstVal::Num(43000.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "azimuth_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Fixed source direction, deg right of view"),
                description: Some(
                    "Static source direction in camera space, degrees, + to the right of the view axis.",
                ),
                default: Some(ConstVal::Num(0.0)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cut_xfade_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Crossfade in seconds where the delay jumps (camera cuts, radial speed >= 0.9 c).",
                ),
                default: Some(ConstVal::Num(0.01)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "delay",
            schema: SchemaSpec {
                title: Some("Propagation delay: full, doppler only, or none"),
                description: Some(
                    "Propagation delay d / c by a fractional delay line (gives the moving-source Doppler shift): full = the whole delay, doppler = minus each segment's smallest delay (pitch shift without the lag), none = no delay and no Doppler.",
                ),
                default: Some(ConstVal::Str("full")),
                enum_vals: Some(&[
                    ConstVal::Str("full"),
                    ConstVal::Str("doppler"),
                    ConstVal::Str("none"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "distance_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Static source distance in metres from the listener (no trajectory needed).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "elevation_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Static source elevation in camera space, degrees, + up."),
                default: Some(ConstVal::Num(0.0)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "occluders",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Direct sound occlusion by axis-aligned boxes"),
                description: Some(
                    "Static boxes in world metres for follow and positioned events. With distance_m use listener coordinates (+X right, +Y up, +Z forward). Only crossings of the open interior count. Losses add in dB and the lowest enabled cutoff wins. Direct path only, after the reverb send. Continuous follow updates every 32 samples, triggered voices use their onset position. No mesh tracing or diffraction.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["min", "max"],
                    properties: &[
                        FieldSpec {
                            name: "loss_db",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Direct level loss per intersected box in dB"),
                                default: Some(ConstVal::Num(12.0)),
                                minimum: Some(0.0),
                                maximum: Some(120.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "lowpass_hz",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("One-pole cutoff in Hz, 0 bypasses filtering"),
                                description: Some(
                                    "Either 0 or 1 to 0.45 times the sample rate in Hz.",
                                ),
                                default: Some(ConstVal::Num(1500.0)),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "max",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some(
                                    "Upper corner [x, y, z] in metres, above min on each axis",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "min",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Lower corner [x, y, z] in metres"),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pan_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Multiplier on the direction pan"),
                description: Some(
                    "Multiplier of the direction pan sin(atan2(right, forward)); the layer's pan is added.",
                ),
                default: Some(ConstVal::Num(1.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ref_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Distance with 0 dB distance gain, m"),
                description: Some(
                    "Distance in metres where the distance gain is 0 dB: gain = (ref_m / max(d, 0.1 ref_m))^rolloff.",
                ),
                default: Some(ConstVal::Num(1.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rolloff",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Distance gain exponent (1 = inverse distance, -6.02 dB per doubling).",
                ),
                default: Some(ConstVal::Num(1.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sonic_boom",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Add Mach-cone N-wave on supersonic pass"),
                description: Some(
                    "For continuous follow layers, add an N-wave when the moving source Mach cone reaches the camera. Defaults on for turbulent_jet and off for other sources. Uses speed_of_sound_mps.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "speed_of_sound_mps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Sound speed for propagation delay d / c and Doppler."),
                default: Some(ConstVal::Num(343.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};
