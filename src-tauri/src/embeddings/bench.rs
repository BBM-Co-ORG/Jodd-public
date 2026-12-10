//! Phase 5a recall benchmark & unit tests (FTS5-only vs Hybrid RRF).

use crate::embeddings::store::{
    cosine_similarity, decode_f32, encode_f32, rrf_fuse, semantic_search_notes, upsert_embedding,
    RRF_K,
};
use crate::provenance::Actor;
use crate::test_support::{note, temp_db};

fn unit_vec(dims: [f32; 4]) -> Vec<f32> {
    let norm = dims.iter().map(|x| x * x).sum::<f32>().sqrt();
    dims.iter().map(|x| x / norm).collect()
}

#[test]
fn blob_roundtrip_and_cosine_similarity() {
    let v = unit_vec([1.0, 2.0, -0.5, 0.25]);
    let bytes = encode_f32(&v);
    let back = decode_f32(&bytes).unwrap();
    assert_eq!(v, back);
    assert!((cosine_similarity(&v, &back) - 1.0).abs() < 1e-6);
    assert_eq!(cosine_similarity(&v, &[0.0, 0.0, 0.0, 0.0]), 0.0);
    assert!(decode_f32(&[1, 2, 3]).is_none());
}

#[test]
fn hybrid_rrf_beats_fts5_only_on_bilingual_synonym_recall() {
    let db = temp_db();
    let acct = "localfs:kb";

    // Corpus of 6 notes: 3 use exact keywords, 3 use Thai/English paraphrases
    // that literal FTS5 misses (e.g. "งบประมาณรายจ่ายประจำปี" vs "annual budget",
    // "วิธีตั้งค่าเซิร์ฟเวอร์" vs "server deployment", "สรุปประชุมลูกค้า" vs "client sync").
    let docs = [
        ("n1", "Annual Budget Plan 2026", "<div>Q4 revenue targets and tax forecast</div>", [0.95, 0.1, 0.0, 0.0]),
        ("n2", "งบประมาณรายจ่ายประจำปี 2569", "<div>แผนการเงินและค่าใช้จ่ายบริษัท</div>", [0.92, 0.15, 0.0, 0.0]),
        ("n3", "Server Deployment Guide", "<div>nginx reverse proxy systemd service</div>", [0.0, 0.95, 0.1, 0.0]),
        ("n4", "วิธีตั้งค่าเซิร์ฟเวอร์", "<div>คู่มือติดตั้งระบบบน Ubuntu</div>", [0.0, 0.92, 0.15, 0.0]),
        ("n5", "Weekend Grocery List", "<div>milk eggs coffee beans</div>", [0.0, 0.0, 0.95, 0.1]),
        ("n6", "Client Sync Notes", "<div>follow up deliverables next Tuesday</div>", [0.0, 0.0, 0.1, 0.95]),
    ];

    for (uuid, title, body, vec) in &docs {
        let mut n = note(acct, uuid).title(title).build();
        n.body_html = (*body).to_string();
        db.insert_local_new(&n, &Actor::test()).unwrap();
        upsert_embedding(&db, acct, uuid, "bge-m3", "h", &unit_vec(*vec)).unwrap();
    }

    // Query: "งบประมาณ" (Thai) -> should recall both Thai (n2) AND English paraphrase (n1).
    let q_vec = unit_vec([0.94, 0.12, 0.0, 0.0]);
    let fts_hits: Vec<String> = db
        .search_notes(Some(acct), None, "งบประมาณ", &[])
        .unwrap()
        .into_iter()
        .map(|n| n.uuid)
        .collect();
    let vec_hits: Vec<String> = semantic_search_notes(&db, "bge-m3", &q_vec, Some(acct), None, &[], 5)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n.uuid)
        .collect();
    let hybrid: Vec<String> = rrf_fuse(&[&fts_hits, &vec_hits], RRF_K)
        .into_iter()
        .map(|(id, _)| id)
        .collect();

    let expected = ["n1", "n2"];
    let fts_recall = expected.iter().filter(|id| fts_hits.iter().any(|h| h == *id)).count();
    let hybrid_recall = expected
        .iter()
        .filter(|id| hybrid.iter().take(3).any(|h| h == *id))
        .count();

    assert_eq!(fts_recall, 1, "FTS5 alone misses cross-lingual paraphrase n1");
    assert_eq!(hybrid_recall, 2, "Hybrid RRF recalls both n2 and n1 in top-3");
    assert_eq!(hybrid[0], "n2", "exact FTS5+vector match ranks #1");
}
