use std::hint::black_box;

use cohere_melody::templating::{
    Message, RenderCmd3Options, RenderCmd4Options, RenderCmd5Options, render_cmd3, render_cmd4,
    render_cmd5,
};

fn main() {
    divan::main();
}

fn messages() -> Vec<Message> {
    serde_json::from_str(
        r#"[{"role":"user","content":[{"type":"text","text":"What is the capital of France?"}]}]"#,
    )
    .unwrap()
}

#[divan::bench(args = [true, false])]
fn cmd3(bencher: divan::Bencher, use_jinja: bool) {
    let opts = RenderCmd3Options {
        messages: messages(),
        use_jinja,
        ..Default::default()
    };
    render_cmd3(&opts).unwrap();
    bencher.bench_local(|| render_cmd3(black_box(&opts)).unwrap());
}

#[divan::bench(args = [true, false])]
fn cmd4(bencher: divan::Bencher, use_jinja: bool) {
    let opts = RenderCmd4Options {
        messages: messages(),
        use_jinja,
        ..Default::default()
    };
    render_cmd4(&opts).unwrap();
    bencher.bench_local(|| render_cmd4(black_box(&opts)).unwrap());
}

#[divan::bench]
fn cmd5(bencher: divan::Bencher) {
    let opts = RenderCmd5Options {
        messages: messages(),
        ..Default::default()
    };
    render_cmd5(&opts).unwrap();
    bencher.bench_local(|| render_cmd5(black_box(&opts)).unwrap());
}

#[divan::bench]
fn cmd5_custom(bencher: divan::Bencher) {
    let opts = RenderCmd5Options {
        messages: messages(),
        template_jinja: concat!(
            "{# custom template #}",
            include_str!("../gen/templates/jinja/cmd5.jinja")
        ),
        ..Default::default()
    };
    render_cmd5(&opts).unwrap();
    bencher.bench_local(|| render_cmd5(black_box(&opts)).unwrap());
}
