//! Markdown from senders, rendered for the browser without letting a
//! message run script or call out of the page.

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};

/// Whether a link may point at `url`: the web, mail, or a page of
/// transom's own.
fn allowed(url: &str) -> bool {
    url.starts_with("https://")
        || url.starts_with("http://")
        || url.starts_with("mailto:")
        || (url.starts_with('/') && !url.starts_with("//"))
        || url.starts_with('#')
}

/// Renders `markdown` to HTML. Raw HTML in it is shown as text. A link to
/// anything but the web, mail, or transom itself is shown as its text. An
/// image is shown as a link to it, rather than loaded, so a message cannot
/// learn when it is read by loading one.
pub(crate) fn render(markdown: &str) -> String {
    render_with(markdown, &[]).0
}

/// Renders `markdown` as `render` does, except that an image naming one of
/// `attached`, a list of attachment names and their URLs, is shown: it is
/// served by transom itself, so loading it tells no one else anything.
/// Returns the HTML and the names it showed.
pub(crate) fn render_with(markdown: &str, attached: &[(String, String)]) -> (String, Vec<String>) {
    rendered(Parser::new_ext(markdown, options()), attached)
}

/// Renders a reply as `render` does, except that each line break in it is
/// kept: people write a reply as plain text, in a box that shows it so.
pub(crate) fn render_reply(markdown: &str) -> String {
    let events = Parser::new_ext(markdown, options()).flat_map(|event| match event {
        Event::SoftBreak => vec![Event::HardBreak],
        // A block of raw HTML comes a line at a time.
        Event::Html(raw) => vec![
            Event::Text(CowStr::from(raw.trim_end().to_owned())),
            Event::HardBreak,
        ],
        other => vec![other],
    });
    rendered(events, &[]).0
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// The HTML of `events`, made safe, and the names of the images in
/// `attached` that it shows.
fn rendered<'a>(
    events: impl Iterator<Item = Event<'a>>,
    attached: &[(String, String)],
) -> (String, Vec<String>) {
    let mut dropped_links = 0_usize;
    // Whether each image now open is shown, rather than made a link.
    let mut images: Vec<bool> = Vec::new();
    let mut shown = Vec::new();
    let events = events.filter_map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Some(Event::Text(raw)),
        Event::Start(Tag::Link { dest_url, .. }) if !allowed(&dest_url) => {
            dropped_links += 1;
            None
        }
        Event::End(TagEnd::Link) if dropped_links > 0 => {
            dropped_links -= 1;
            None
        }
        Event::Start(Tag::Image {
            dest_url,
            title,
            id,
            link_type,
        }) => {
            if let Some((name, url)) = attached.iter().find(|(name, _)| *name == *dest_url) {
                images.push(true);
                shown.push(name.clone());
                return Some(Event::Start(Tag::Image {
                    link_type,
                    dest_url: CowStr::from(url.clone()),
                    title,
                    id,
                }));
            }
            images.push(false);
            Some(Event::Start(Tag::Link {
                link_type,
                dest_url: if allowed(&dest_url) {
                    dest_url
                } else {
                    CowStr::from("#")
                },
                title,
                id,
            }))
        }
        Event::End(TagEnd::Image) if images.pop() == Some(true) => Some(Event::End(TagEnd::Image)),
        Event::End(TagEnd::Image) => Some(Event::End(TagEnd::Link)),
        other => Some(other),
    });
    let mut rendered = String::new();
    html::push_html(&mut rendered, events);
    (rendered, shown)
}

/// The first line of `markdown`'s text, with its marks taken out, as a
/// list shows a message under its title: `**94%** full` reads `94% full`,
/// a list item loses its bullet, and a link keeps its words.
pub(crate) fn first_line(markdown: &str) -> String {
    let mut line = String::new();
    for event in Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH) {
        let ends_a_line = matches!(
            event,
            Event::SoftBreak
                | Event::HardBreak
                | Event::Start(Tag::CodeBlock(_))
                | Event::End(
                    TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock
                )
        );
        if ends_a_line && !line.trim().is_empty() {
            break;
        }
        if let Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) =
            event
        {
            line.push_str(&text);
        }
    }
    // A code block is one text with every line of the code in it.
    line.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::{first_line, render, render_reply, render_with};

    #[test]
    fn the_first_line_loses_its_marks() {
        let cases = [
            (
                "A pod in **paperless/web** restarted.",
                "A pod in paperless/web restarted.",
            ),
            ("Took 4 minutes.\nNothing failed.", "Took 4 minutes."),
            ("\n\n- first item\n- second", "first item"),
            ("# Heading\n\nBody", "Heading"),
            ("```\n\n2 failed\n3 passed\n```\nSee above.", "2 failed"),
            (
                "See [the run](https://ci/7) and `logs`.",
                "See the run and logs.",
            ),
            ("<b>raw</b>", "<b>raw</b>"),
            ("", ""),
        ];
        for (markdown, line) in cases {
            assert_eq!(first_line(markdown), line, "{markdown:?}");
        }
    }

    #[test]
    fn renders_markdown() {
        assert_eq!(
            render("The disk is at **94%**."),
            "<p>The disk is at <strong>94%</strong>.</p>\n"
        );
    }

    #[test]
    fn shows_raw_html_as_text() {
        let rendered = render("<script>alert(1)</script> and <b>bold</b>");
        assert!(!rendered.contains("<script>"), "{rendered}");
        assert!(rendered.contains("&lt;script&gt;"), "{rendered}");
    }

    #[test]
    fn a_reply_keeps_its_line_breaks() {
        let cases = [
            ("One\ntwo\n\nthree", "<p>One<br />\ntwo</p>\n<p>three</p>\n"),
            ("- one\n- two", "<ul>\n<li>one</li>\n<li>two</li>\n</ul>\n"),
            (
                "<div>\nraw\n</div>",
                "&lt;div&gt;<br />\nraw<br />\n&lt;/div&gt;<br />\n",
            ),
            (
                "[bad](javascript:x) ![far](//evil)",
                "<p>bad <a href=\"#\">far</a></p>\n",
            ),
        ];
        for (markdown, rendered) in cases {
            assert_eq!(render_reply(markdown), rendered, "{markdown:?}");
        }
    }

    #[test]
    fn keeps_only_safe_links() {
        let rendered = render(
            "[web](https://grafana/d) [page](/exchanges/1) [mail](mailto:a@b) [bad](javascript:alert(1)) [far](//evil)",
        );
        assert!(
            rendered.contains(r#"<a href="https://grafana/d">web</a>"#),
            "{rendered}"
        );
        assert!(
            rendered.contains(r#"<a href="/exchanges/1">page</a>"#),
            "{rendered}"
        );
        assert!(
            rendered.contains(r#"<a href="mailto:a@b">mail</a>"#),
            "{rendered}"
        );
        assert!(!rendered.contains("javascript"), "{rendered}");
        assert!(!rendered.contains("//evil"), "{rendered}");
        assert!(
            rendered.contains("bad") && rendered.contains("far"),
            "{rendered}"
        );
    }

    #[test]
    fn shows_images_as_links_instead_of_loading_them() {
        let rendered =
            render("![graph](https://tracker.example.com/pixel.png) ![bad](javascript:x)");
        assert!(!rendered.contains("<img"), "{rendered}");
        assert!(
            rendered.contains(r#"<a href="https://tracker.example.com/pixel.png">graph</a>"#),
            "{rendered}"
        );
        assert!(rendered.contains(r##"<a href="#">bad</a>"##), "{rendered}");
    }

    #[test]
    fn shows_the_messages_own_images() {
        let attached = [(
            "graph.png".to_owned(),
            "/exchanges/1/attachments/graph.png".to_owned(),
        )];
        let (rendered, shown) = render_with(
            "![the graph](graph.png) ![far](https://x.example/y.png)",
            &attached,
        );
        assert!(
            rendered
                .contains(r#"<img src="/exchanges/1/attachments/graph.png" alt="the graph" />"#),
            "{rendered}"
        );
        assert!(
            rendered.contains(r#"<a href="https://x.example/y.png">far</a>"#),
            "{rendered}"
        );
        assert_eq!(shown, ["graph.png"]);
    }
}
