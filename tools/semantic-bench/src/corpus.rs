//! Synthetic fixtures only. Never open a mailbox or arbitrary attachment in this benchmark.
use anyhow::{Result, ensure};
use lopdf::{Document, Stream, dictionary};

fn pdf_pages() -> Result<Vec<String>> {
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let font = doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    let mut kids = Vec::new();
    for line in [
        "Seattle office lease agreement. Rent is due on the first of each month.",
        "Early termination requires ninety days of written notice to the landlord.",
    ] {
        let body = format!("BT /F1 12 Tf 40 700 Td ({line}) Tj ET");
        let stream = doc.add_object(Stream::new(dictionary! {}, body.into_bytes()));
        let page =
            doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream,"Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}}});
        kids.push(page.into());
    }
    doc.objects.insert(
        pages,
        dictionary! {
            "Type"=>"Pages","Count"=>2,"Kids"=>kids,"MediaBox"=>vec![0.into(),0.into(),612.into(),792.into()],
        }
        .into(),
    );
    let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    doc.trailer.set("Root", root);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes)?;
    let parsed = Document::load_mem(&bytes)?;
    let texts = (1..=2).map(|p| parsed.extract_text(&[p])).collect::<Result<Vec<_>, _>>()?;
    ensure!(texts[1].contains("ninety days"), "PDF passage missing {texts:?}");
    Ok(texts)
}

// Series and exception are separate indexable records. Calendar expansion belongs to the engine.
pub fn documents() -> Result<Vec<(&'static str, String)>> {
    let mut docs = vec![
        ("mail/release", "We decided to push the product launch back to June because certification is late."),
        ("mail/flight", "The airline refunded the unused return ticket to the original credit card."),
        ("mail/budget", "We can lower cloud costs by shutting down idle test servers overnight."),
        ("mail/artwork", "The design team approved the new blue logo for the product launch."),
        ("mail/office", "Please reimburse the Seattle team for lunch during the office move."),
        ("mail/renewal", "Our software subscription renews automatically in September."),
        ("event/finance", "Quarterly budget review with the finance team in the Cedar conference room."),
        ("event/demo/weekly", "Weekly customer demo every Monday at 10 am in the main auditorium."),
        ("event/demo/2026-12-14", "Exception for December 14: the customer demo moved to Tuesday at noon by video call."),
        ("event/launch", "Marketing kickoff for launch publicity and social media planning."),
        ("event/train", "Workshop on reducing business travel costs and booking cheaper rail tickets."),
        ("event/hiring", "Interviews for the backend engineering position on Friday morning."),
    ]
    .into_iter()
    .map(|(id, t)| (id, format!("passage: {t}")))
    .collect::<Vec<_>>();
    for (id, page) in ["file/lease.pdf#1", "file/lease.pdf#2"].into_iter().zip(pdf_pages()?) {
        docs.push((id, format!("passage: Seattle lease. {}", page.trim())));
    }
    Ok(docs)
}

pub const QUERIES: [(&str, &str); 12] = [
    ("Why did we delay releasing the product?", "mail/release"),
    ("How did I get my plane fare back?", "mail/flight"),
    ("How can we cut our infrastructure bill?", "mail/budget"),
    ("Who signed off on the brand mark?", "mail/artwork"),
    ("When will my software plan roll over?", "mail/renewal"),
    ("¿Dónde es la reunión de presupuesto?", "event/finance"),
    ("What is the usual time for the weekly customer demo?", "event/demo/weekly"),
    ("Which customer demo was rescheduled for a Tuesday video call?", "event/demo/2026-12-14"),
    ("When do we meet candidates for the developer role?", "event/hiring"),
    ("When must the monthly rental payment arrive?", "file/lease.pdf#1"),
    ("How far ahead do we have to tell the landlord we are leaving?", "file/lease.pdf#2"),
    ("¿Con cuánta anticipación hay que avisar para cancelar el alquiler?", "file/lease.pdf#2"),
];

#[test]
fn known_answers_resolve() -> Result<()> {
    let docs = documents()?;
    for (_, expected) in QUERIES {
        assert_eq!(docs.iter().filter(|(id, _)| *id == expected).count(), 1);
    }
    Ok(())
}
