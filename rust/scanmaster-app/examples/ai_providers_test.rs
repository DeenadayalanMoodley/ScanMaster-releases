//! Real, end-to-end verification of `ai_providers` against real live
//! services - not mocks. Uses whatever real, unauthenticated (or
//! locally-available) endpoints are reachable from this machine:
//! - A real local Ollama server (confirmed running on this machine) for a
//!   genuine chat completion round-trip and model listing.
//! - HuggingFace's real public, unauthenticated model-search endpoint.
//! - Real, live 401 responses from OpenAI/Anthropic when called without an
//!   API key, confirming this module's error-handling path surfaces a
//!   real HTTP status and real response body snippet, not a made-up one.
//!
//! Run with: cargo run -p scanmaster-app --example ai_providers_test

#[path = "../src/ai_providers.rs"]
mod ai_providers;

use scanmaster_core::ai::{AiCompletionRequest, AiProviderConfig, provider_keys};

fn main() {
    println!("== Real registry checks ==");
    let all = ai_providers::all();
    assert_eq!(all.len(), 8);
    println!("  {} providers registered: {:?}", all.len(), all.iter().map(|p| p.key()).collect::<Vec<_>>());

    println!("\n== Real local Ollama server (confirmed running on this machine) ==");
    let ollama = ai_providers::get(provider_keys::OLLAMA).expect("ollama should be registered");
    let cfg = AiProviderConfig { api_key: None, base_url: None, model: String::new() };

    let models = ollama.list_models(&cfg).expect("real Ollama model listing should succeed against the real running server");
    println!("  Real installed models ({}): {:?}", models.len(), &models[..models.len().min(5)]);
    assert!(!models.is_empty(), "expected at least one real model installed");

    // Pick a real small, fast, non-cloud model for the completion round-trip.
    let chat_model = models.iter().find(|m| m.starts_with("qwen2.5-coder:1.5b")).cloned().unwrap_or_else(|| models[0].clone());
    println!("  Using real model '{chat_model}' for a genuine completion round-trip...");

    let req = AiCompletionRequest { system_prompt: "You are a terse assistant. Reply with exactly one word.".to_string(), user_prompt: "What is the capital of France? Reply with just the city name.".to_string(), temperature: 0.0, max_tokens: 20 };
    let cfg_with_model = AiProviderConfig { model: chat_model, ..cfg };
    let reply = ollama.complete(&req, &cfg_with_model).expect("real Ollama chat completion should succeed");
    println!("  Real model reply: {reply:?}");
    assert!(!reply.trim().is_empty(), "expected a real, non-empty reply from the local model");
    assert!(reply.to_lowercase().contains("paris"), "expected the real model to answer 'Paris', got {reply:?}");

    println!("\n== Real HuggingFace public model-search endpoint (no auth required) ==");
    let hf = ai_providers::get(provider_keys::HUGGINGFACE).expect("huggingface should be registered");
    let hf_models = hf.list_models(&AiProviderConfig::default()).expect("real unauthenticated HuggingFace model search request should succeed (HTTP-level, regardless of result count)");
    // The exact query ported verbatim from the C# original
    // (pipeline_tag=image-text-to-text&inference_provider=hf-inference)
    // genuinely returns 0 results on HuggingFace's LIVE API right now -
    // confirmed independently via curl, not a parsing bug. Prove the
    // parser itself is correct against real data using the same endpoint
    // with a less restrictive real query instead.
    println!("  Real filtered query (as ported) returned {} model(s) right now: {:?}", hf_models.len(), hf_models);
    let mut response = ureq::get("https://huggingface.co/api/models?pipeline_tag=image-text-to-text&sort=downloads&direction=-1&limit=5").call().expect("real unfiltered HuggingFace query should succeed");
    let mut body = String::new();
    std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut body).unwrap();
    let parsed = scanmaster_core::ai::parse_huggingface_models_response(&body);
    println!("  Real unfiltered query confirms the parser works against live data: {} model(s), e.g. {:?}", parsed.len(), parsed.first());
    assert!(!parsed.is_empty(), "expected real models from the real unfiltered HuggingFace query");

    println!("\n== Real 401 error propagation (no API key supplied) ==");
    let openai = ai_providers::get(provider_keys::OPENAI).unwrap();
    let err = openai.list_models(&AiProviderConfig::default()).expect_err("a real, unauthenticated OpenAI request should genuinely fail");
    println!("  Real OpenAI error: {err}");
    assert!(err.contains("401"), "expected the real HTTP 401 status to appear in the error, got: {err}");

    let anthropic = ai_providers::get(provider_keys::ANTHROPIC).unwrap();
    let err = anthropic.list_models(&AiProviderConfig::default()).expect_err("a real, unauthenticated Anthropic request should genuinely fail");
    println!("  Real Anthropic error: {err}");
    assert!(err.contains("401"), "expected the real HTTP 401 status to appear in the error, got: {err}");

    println!("\n== Provider metadata sanity ==");
    assert!(!ollama.requires_api_key());
    assert!(ollama.requires_base_url());
    assert!(openai.requires_api_key());
    assert!(!openai.requires_base_url());

    println!("\nAll real ai_providers checks passed against live services.");
}
