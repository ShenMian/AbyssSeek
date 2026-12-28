use super::reply::template_text;
use nsh_core::platform::Locale;
use super::types::{ApiErrorKind, AssistantMessage, ReplyStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticePresentation {
    Error,
    Response,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeAction {
    ApiKey,
    TopUp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub presentation: NoticePresentation,
    pub action: Option<NoticeAction>,
}

/// The notice shown under an error, refusal, or template reply.
pub fn describe_reply(reply: &AssistantMessage, locale: Locale) -> Option<Notice> {
    if reply.status == ReplyStatus::Error
        && let Some(error) = &reply.error {
            let message = match (&error.local_key, &error.local_param) {
                (Some(key), param) if crate::has_translation(locale, key) => match param {
                    Some(value) => crate::translate_args(locale, key, &[("size", value), ("count", value), ("limit", value)]),
                    None => crate::translate(locale, key).to_owned(),
                },
                _ => error.message.clone(),
            };
            if error.kind == ApiErrorKind::Upload {
                let text = if message.is_empty() {
                    crate::translate(locale, "upload.file.status.failed").to_owned()
                } else {
                    message
                };
                return Some(Notice {
                    text,
                    presentation: NoticePresentation::Error,
                    action: None,
                });
            }
            if error.kind == ApiErrorKind::Network {
                return Some(Notice {
                    text: crate::translate(locale, "common.network.error.toast").to_owned(),
                    presentation: NoticePresentation::Error,
                    action: None,
                });
            }
            return Some(match error.status {
                Some(401) => Notice {
                    text: crate::translate(locale, "reply.invalid.api.key").to_owned(),
                    presentation: NoticePresentation::Error,
                    action: Some(NoticeAction::ApiKey),
                },
                Some(402) => Notice {
                    text: crate::translate(locale, "reply.insufficient.balance").to_owned(),
                    presentation: NoticePresentation::Error,
                    action: Some(NoticeAction::TopUp),
                },
                Some(429) => Notice {
                    text: crate::translate(locale, "reply.rate.limited").to_owned(),
                    presentation: NoticePresentation::Error,
                    action: None,
                },
                Some(code) if code >= 500 => Notice {
                    text: crate::translate(locale, "completion.server.busy.toast").to_owned(),
                    presentation: NoticePresentation::Error,
                    action: None,
                },
                _ => Notice {
                    text: if message.is_empty() {
                        crate::translate(locale, "unknown.error").to_owned()
                    } else {
                        message
                    },
                    presentation: NoticePresentation::Error,
                    action: None,
                },
            });
        }
    let template = template_text(reply);
    if reply.status == ReplyStatus::Error && !template.is_empty() {
        return Some(Notice {
            text: template,
            presentation: NoticePresentation::Error,
            action: None,
        });
    }
    if reply.stop_reason == Some(super::types::StopReason::Refusal) {
        return Some(Notice {
            text: if template.is_empty() {
                crate::translate(locale, "reply.refused").to_owned()
            } else {
                template
            },
            presentation: NoticePresentation::Response,
            action: None,
        });
    }
    if !template.is_empty() {
        return Some(Notice {
            text: template,
            presentation: NoticePresentation::Response,
            action: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{ApiErrorKind, ReplyBlock, ReplyError, StopReason};

    fn error_reply(error: ReplyError) -> AssistantMessage {
        AssistantMessage {
            status: ReplyStatus::Error,
            error: Some(error),
            ..Default::default()
        }
    }

    fn template_reply(text: &str, is_template: bool) -> AssistantMessage {
        AssistantMessage {
            status: ReplyStatus::Done,
            blocks: vec![ReplyBlock::Text {
                text: text.to_owned(),
                citations: Vec::new(),
                is_template,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn translates_local_error_keys_with_parameters() {
        let locale = Locale::EN_US;
        let notice = describe_reply(
            &error_reply(ReplyError {
                kind: ApiErrorKind::Http,
                message: String::new(),
                status: Some(400),
                local_key: Some("upload.max.mb.size".into()),
                local_param: Some("20".into()),
                retryable: None,
            }),
            locale,
        )
        .unwrap();
        assert_eq!(
            notice.text,
            crate::translate_args(locale, "upload.max.mb.size", &[("size", "20")])
        );
        assert_eq!(notice.presentation, NoticePresentation::Error);
        assert_eq!(notice.action, None);

        let notice = describe_reply(
            &error_reply(ReplyError {
                kind: ApiErrorKind::Http,
                message: "fallback text".into(),
                status: None,
                local_key: Some("unknown.local.key".into()),
                local_param: None,
                retryable: None,
            }),
            locale,
        )
        .unwrap();
        assert_eq!(notice.text, "fallback text");
    }

    #[test]
    fn describes_upload_and_network_errors() {
        let locale = Locale::EN_US;
        let upload = describe_reply(
            &error_reply(ReplyError {
                kind: ApiErrorKind::Upload,
                message: String::new(),
                status: None,
                local_key: None,
                local_param: None,
                retryable: None,
            }),
            locale,
        )
        .unwrap();
        assert_eq!(upload.text, crate::translate(locale, "upload.file.status.failed"));
        assert_eq!(upload.presentation, NoticePresentation::Error);
        assert_eq!(upload.action, None);

        let upload_message = describe_reply(
            &error_reply(ReplyError {
                kind: ApiErrorKind::Upload,
                message: "upload failed".into(),
                status: Some(400),
                local_key: None,
                local_param: None,
                retryable: None,
            }),
            locale,
        )
        .unwrap();
        assert_eq!(upload_message.text, "upload failed");

        let network = describe_reply(
            &error_reply(ReplyError {
                kind: ApiErrorKind::Network,
                message: "offline".into(),
                status: None,
                local_key: None,
                local_param: None,
                retryable: None,
            }),
            locale,
        )
        .unwrap();
        assert_eq!(network.text, crate::translate(locale, "common.network.error.toast"));
        assert_eq!(network.presentation, NoticePresentation::Error);
        assert_eq!(network.action, None);
    }

    #[test]
    fn maps_http_statuses_to_notices_and_actions() {
        let locale = Locale::EN_US;
        let notice = |status| {
            describe_reply(
                &error_reply(ReplyError {
                    kind: ApiErrorKind::Http,
                    message: String::new(),
                    status: Some(status),
                    local_key: None,
                    local_param: None,
                    retryable: None,
                }),
                locale,
            )
            .unwrap()
        };
        let unauthorized = notice(401);
        assert_eq!(unauthorized.text, crate::translate(locale, "reply.invalid.api.key"));
        assert_eq!(unauthorized.action, Some(NoticeAction::ApiKey));
        let balance = notice(402);
        assert_eq!(balance.text, crate::translate(locale, "reply.insufficient.balance"));
        assert_eq!(balance.action, Some(NoticeAction::TopUp));
        let rate = notice(429);
        assert_eq!(rate.text, crate::translate(locale, "reply.rate.limited"));
        assert_eq!(rate.action, None);
        let busy = notice(503);
        assert_eq!(
            busy.text,
            crate::translate(locale, "completion.server.busy.toast")
        );
        assert_eq!(busy.action, None);
        assert_eq!(notice(418).text, crate::translate(locale, "unknown.error"));

        let message = describe_reply(
            &error_reply(ReplyError {
                kind: ApiErrorKind::Http,
                message: "custom message".into(),
                status: Some(400),
                local_key: None,
                local_param: None,
                retryable: None,
            }),
            locale,
        )
        .unwrap();
        assert_eq!(message.text, "custom message");
        assert_eq!(message.presentation, NoticePresentation::Error);
    }

    #[test]
    fn describes_refusals_and_templates() {
        let locale = Locale::EN_US;
        let refused = AssistantMessage {
            stop_reason: Some(StopReason::Refusal),
            ..Default::default()
        };
        let notice = describe_reply(&refused, locale).unwrap();
        assert_eq!(notice.text, crate::translate(locale, "reply.refused"));
        assert_eq!(notice.presentation, NoticePresentation::Response);
        assert_eq!(notice.action, None);

        let mut refused_template = template_reply("blocked by policy", true);
        refused_template.stop_reason = Some(StopReason::Refusal);
        let notice = describe_reply(&refused_template, locale).unwrap();
        assert_eq!(notice.text, "blocked by policy");
        assert_eq!(notice.presentation, NoticePresentation::Response);

        let template = template_reply("template response", true);
        let notice = describe_reply(&template, locale).unwrap();
        assert_eq!(notice.text, "template response");
        assert_eq!(notice.presentation, NoticePresentation::Response);

        let mut error_template = template_reply("template error", true);
        error_template.status = ReplyStatus::Error;
        let notice = describe_reply(&error_template, locale).unwrap();
        assert_eq!(notice.text, "template error");
        assert_eq!(notice.presentation, NoticePresentation::Error);

        let normal = template_reply("normal answer", false);
        assert_eq!(describe_reply(&normal, locale), None);
        assert_eq!(describe_reply(&AssistantMessage::default(), locale), None);
    }
}
