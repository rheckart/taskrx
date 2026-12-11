//! Authenticated NIH RxNorm & NLM DailyMed proxy endpoints:
//! - `GET /v1/rxnorm/search?q=...`
//! - `GET /v1/rxnorm/rxcui/{rxcui}`
//! - `GET /v1/rxnorm/ndc?ndc=<code_or_comma_list>`
//! - `GET /v1/rxnorm/image?rxcui=<digits>`

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::future::join_all;
use reqwest::Url;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::authenticate_request;
use crate::{AppState, RelayError};

const RXNORM_TIMEOUT: Duration = Duration::from_secs(5);
const RXNORM_IMAGE_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_RXNORM_RESULTS: usize = 10;
const MAX_NDC_CANDIDATES: usize = 3;
const MAX_RXCUI_LEN: usize = 20;
const MAX_SETID_LEN: usize = 128;
const MAX_SPLS_TO_CHECK: usize = 3;
const MAX_MEDIA_ITEMS_PER_SPL: usize = 10;
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const INITIAL_IMAGE_CAPACITY_CAP: usize = 256 * 1024;
const IMAGE_CACHE_CONTROL: &str = "private, max-age=604800";

#[derive(Debug, Clone, PartialEq, Eq)]
struct UrlOrigin {
    scheme: String,
    host: String,
    port: u16,
}

impl UrlOrigin {
    fn from_url(url: &Url) -> Option<Self> {
        let scheme = url.scheme().to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let host = url.host_str()?.to_ascii_lowercase();
        let port = url.port_or_known_default()?;
        Some(Self { scheme, host, port })
    }

    fn from_str(raw: &str) -> Option<Self> {
        let parsed = Url::parse(raw).ok()?;
        Self::from_url(&parsed)
    }
}

/// Builds a `reqwest::Client` for official DailyMed label image downloads that
/// refuses cross-origin redirects to prevent SSRF.
pub(crate) fn build_image_http_client(dailymed_base_url: &str) -> Result<reqwest::Client, RelayError> {
    let allowed_origin = UrlOrigin::from_str(dailymed_base_url);
    let policy = match allowed_origin {
        Some(origin) => Policy::custom(move |attempt| {
            if attempt.previous().len() >= 3 {
                return attempt.error("too many redirects");
            }
            match UrlOrigin::from_url(attempt.url()) {
                Some(next) if next == origin => attempt.follow(),
                _ => attempt.error("blocked cross-origin image redirect"),
            }
        }),
        None => Policy::none(),
    };

    reqwest::Client::builder()
        .timeout(RXNORM_IMAGE_TIMEOUT)
        .redirect(policy)
        .build()
        .map_err(|e| RelayError::Http(format!("Failed to build image HTTP client: {e}")))
}

#[derive(Debug, Deserialize)]
pub(crate) struct RxNormSearchQuery {
    #[serde(default)]
    q: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct RxNormItem {
    rxcui: String,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RxNormSearchApiResponse {
    approximate_group: Option<RxNormApproximateGroup>,
}

#[derive(Debug, Deserialize)]
struct RxNormApproximateGroup {
    candidate: Option<Vec<RxNormCandidate>>,
}

#[derive(Debug, Deserialize)]
struct RxNormCandidate {
    rxcui: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RxNormPropertiesApiResponse {
    properties: Option<RxNormProperties>,
}

#[derive(Debug, Deserialize)]
struct RxNormProperties {
    #[serde(default)]
    rxcui: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    synonym: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RxNormNdcQuery {
    #[serde(default)]
    ndc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct RxNormNdcCandidate {
    rxcui: String,
    name: String,
    ndc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    strength: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dosage_form: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NdcPropertiesApiResponse {
    ndc_property_list: Option<NdcPropertyList>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NdcPropertyList {
    ndc_property: Option<Vec<NdcProperty>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NdcProperty {
    #[serde(default)]
    ndc_item: Option<String>,
    #[serde(default)]
    ndc10: Option<String>,
    #[serde(default)]
    rxcui: Option<String>,
    #[serde(default)]
    property_concept_list: Option<NdcPropertyConceptList>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NdcPropertyConceptList {
    property_concept: Option<Vec<NdcPropertyConcept>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NdcPropertyConcept {
    #[serde(default)]
    prop_name: Option<String>,
    #[serde(default)]
    prop_value: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RxCuiLookupApiResponse {
    id_group: Option<RxCuiIdGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RxCuiIdGroup {
    rxnorm_id: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AllPropertiesApiResponse {
    prop_concept_group: Option<PropConceptGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PropConceptGroup {
    prop_concept: Option<Vec<NdcPropertyConcept>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelatedApiResponse {
    related_group: Option<RelatedGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelatedGroup {
    concept_group: Option<Vec<RelatedConceptGroup>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelatedConceptGroup {
    #[serde(default)]
    concept_properties: Option<Vec<RelatedConceptProperty>>,
}

#[derive(Debug, Deserialize)]
struct RelatedConceptProperty {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RxNormImageQuery {
    #[serde(default)]
    rxcui: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DailyMedSplsResponse {
    #[serde(default)]
    data: Vec<DailyMedSplEntry>,
}

#[derive(Debug, Deserialize)]
struct DailyMedSplEntry {
    #[serde(default)]
    setid: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DailyMedMediaResponse {
    data: Option<DailyMedMediaData>,
}

#[derive(Debug, Deserialize)]
struct DailyMedMediaData {
    #[serde(default)]
    media: Vec<DailyMedMediaItem>,
}

#[derive(Debug, Deserialize)]
struct DailyMedMediaItem {
    #[serde(default)]
    mime_type: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Clone)]
struct NdcSeed {
    rxcui: String,
    ndc: String,
    strength: Option<String>,
    dosage_form: Option<String>,
}

pub(crate) async fn rxnorm_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RxNormSearchQuery>,
) -> Result<Json<Value>, RelayError> {
    let _session = authenticate_request(&state, &headers).await?;
    let q = query.q.as_deref().map(str::trim).unwrap_or("");
    if q.is_empty() {
        return Ok(Json(json!({ "results": [] })));
    }

    let base = state.config.rxnorm_base_url.trim_end_matches('/');
    let url = format!("{base}/approximateTerm.json");
    let max_entries = MAX_RXNORM_RESULTS.to_string();

    let results = match state
        .http
        .get(&url)
        .query(&[("term", q), ("maxEntries", max_entries.as_str())])
        .timeout(RXNORM_TIMEOUT)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            match resp.json::<RxNormSearchApiResponse>().await {
                Ok(parsed) => parsed
                    .approximate_group
                    .and_then(|g| g.candidate)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|c| {
                        let rxcui = c.rxcui?.trim().to_string();
                        let name = c.name?.trim().to_string();
                        if rxcui.is_empty() || name.is_empty() {
                            None
                        } else {
                            Some(RxNormItem { rxcui, name })
                        }
                    })
                    .take(MAX_RXNORM_RESULTS)
                    .collect(),
                Err(_) => Vec::new(),
            }
        }
        _ => Vec::new(),
    };

    Ok(Json(json!({ "results": results })))
}

pub(crate) async fn rxnorm_by_rxcui(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(rxcui): Path<String>,
) -> Result<Json<Value>, RelayError> {
    let _session = authenticate_request(&state, &headers).await?;
    let trimmed = rxcui.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains('/') {
        return Ok(Json(json!({ "result": null })));
    }

    let encoded = percent_encode_segment(trimmed);
    let base = state.config.rxnorm_base_url.trim_end_matches('/');
    let url = format!("{base}/rxcui/{encoded}/properties.json");

    let result: Option<RxNormItem> = match state.http.get(&url).timeout(RXNORM_TIMEOUT).send().await {
        Ok(resp) if resp.status().is_success() => {
            match resp.json::<RxNormPropertiesApiResponse>().await {
                Ok(parsed) => parsed.properties.and_then(|props| {
                    let name = props.name?.trim().to_string();
                    if name.is_empty() {
                        return None;
                    }
                    let id = props
                        .rxcui
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| trimmed.to_string());
                    Some(RxNormItem { rxcui: id, name })
                }),
                Err(_) => None,
            }
        }
        _ => None,
    };

    Ok(Json(json!({ "result": result })))
}

/// `GET /v1/rxnorm/ndc?ndc=<code_or_comma_list>`
///
/// Resolves 1..=3 NDC candidates (10-digit, 11-digit, or FDA/CMS hyphenated)
/// through NIH RxNav, deduplicates by `rxcui`, and returns ALL matching candidates.
pub(crate) async fn rxnorm_ndc(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RxNormNdcQuery>,
) -> Result<Json<Value>, RelayError> {
    let _session = authenticate_request(&state, &headers).await?;
    let ndc_candidates = parse_ndc_candidates(query.ndc.as_deref())?;

    let base = state.config.rxnorm_base_url.trim_end_matches('/');
    let seed_lists = join_all(
        ndc_candidates
            .iter()
            .map(|ndc| resolve_ndc_seeds(&state.http, base, ndc)),
    )
    .await;

    // Deduplicate by rxcui while preserving first-seen encounter order and merging
    // optional metadata if a later entry carries strength or dosage form.
    let mut order: Vec<String> = Vec::new();
    let mut by_rxcui: HashMap<String, NdcSeed> = HashMap::new();
    for seeds in seed_lists {
        for seed in seeds {
            if let Some(existing) = by_rxcui.get_mut(&seed.rxcui) {
                if existing.strength.is_none() {
                    existing.strength = seed.strength;
                }
                if existing.dosage_form.is_none() {
                    existing.dosage_form = seed.dosage_form;
                }
            } else if order.len() < MAX_RXNORM_RESULTS {
                order.push(seed.rxcui.clone());
                by_rxcui.insert(seed.rxcui.clone(), seed);
            }
        }
    }

    let unique_seeds: Vec<NdcSeed> = order
        .into_iter()
        .filter_map(|id| by_rxcui.remove(&id))
        .collect();

    let hydrated = join_all(
        unique_seeds
            .into_iter()
            .map(|seed| hydrate_ndc_candidate(&state.http, base, seed)),
    )
    .await;

    let results: Vec<RxNormNdcCandidate> = hydrated.into_iter().flatten().collect();
    Ok(Json(json!({ "results": results })))
}

async fn resolve_ndc_seeds(http: &reqwest::Client, base: &str, ndc: &str) -> Vec<NdcSeed> {
    let mut seeds = Vec::new();
    let ndc_props_url = format!("{base}/ndcproperties.json");

    if let Ok(resp) = http
        .get(&ndc_props_url)
        .query(&[("id", ndc)])
        .timeout(RXNORM_TIMEOUT)
        .send()
        .await
        && resp.status().is_success()
        && let Ok(parsed) = resp.json::<NdcPropertiesApiResponse>().await
    {
        for prop in parsed
            .ndc_property_list
            .and_then(|list| list.ndc_property)
            .unwrap_or_default()
        {
            let Some(rxcui) = prop
                .rxcui
                .as_deref()
                .map(str::trim)
                .filter(|id| is_valid_rxcui(id))
                .map(str::to_string)
            else {
                continue;
            };

            let resolved_ndc = prop
                .ndc_item
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    prop.ndc10
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or(ndc)
                .to_string();

            let (strength, dosage_form) = extract_ndc_concept_metadata(prop.property_concept_list);
            seeds.push(NdcSeed {
                rxcui,
                ndc: resolved_ndc,
                strength,
                dosage_form,
            });
        }
    }

    if !seeds.is_empty() {
        return seeds;
    }

    // Fallback to RxNav `rxcui.json?idtype=NDC&id=...` when `ndcproperties` has no entry.
    let rxcui_url = format!("{base}/rxcui.json");
    if let Ok(resp) = http
        .get(&rxcui_url)
        .query(&[("idtype", "NDC"), ("id", ndc)])
        .timeout(RXNORM_TIMEOUT)
        .send()
        .await
        && resp.status().is_success()
        && let Ok(parsed) = resp.json::<RxCuiLookupApiResponse>().await
    {
        for raw_id in parsed
            .id_group
            .and_then(|g| g.rxnorm_id)
            .unwrap_or_default()
        {
            let trimmed = raw_id.trim();
            if is_valid_rxcui(trimmed) {
                seeds.push(NdcSeed {
                    rxcui: trimmed.to_string(),
                    ndc: ndc.to_string(),
                    strength: None,
                    dosage_form: None,
                });
            }
        }
    }

    seeds
}

fn extract_ndc_concept_metadata(
    list: Option<NdcPropertyConceptList>,
) -> (Option<String>, Option<String>) {
    let mut strength: Option<String> = None;
    let mut dosage_form: Option<String> = None;

    for concept in list.and_then(|l| l.property_concept).unwrap_or_default() {
        let Some(name) = concept.prop_name.as_deref().map(str::trim) else {
            continue;
        };
        let Some(value) = concept
            .prop_value
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        if strength.is_none()
            && (name.eq_ignore_ascii_case("RXN_AVAILABLE_STRENGTH")
                || name.eq_ignore_ascii_case("AVAILABLE_STRENGTH")
                || name.eq_ignore_ascii_case("STRENGTH"))
        {
            strength = Some(value.to_string());
        } else if dosage_form.is_none()
            && (name.eq_ignore_ascii_case("DOSAGE_FORM") || name.eq_ignore_ascii_case("DOSE_FORM"))
        {
            dosage_form = Some(value.to_string());
        }
    }

    (strength, dosage_form)
}

async fn hydrate_ndc_candidate(
    http: &reqwest::Client,
    base: &str,
    seed: NdcSeed,
) -> Option<RxNormNdcCandidate> {
    if !is_valid_rxcui(&seed.rxcui) {
        return None;
    }

    let props_fut = fetch_rxcui_name(http, base, &seed.rxcui);
    let strength_fut = async {
        if seed.strength.is_some() {
            seed.strength
        } else {
            fetch_rxcui_strength(http, base, &seed.rxcui).await
        }
    };
    let form_fut = async {
        if seed.dosage_form.is_some() {
            seed.dosage_form
        } else {
            fetch_rxcui_dosage_form(http, base, &seed.rxcui).await
        }
    };

    let (name, strength, dosage_form) = tokio::join!(props_fut, strength_fut, form_fut);
    let name = name?;

    Some(RxNormNdcCandidate {
        rxcui: seed.rxcui,
        name,
        ndc: seed.ndc,
        strength,
        dosage_form,
    })
}

async fn fetch_rxcui_name(http: &reqwest::Client, base: &str, rxcui: &str) -> Option<String> {
    let url = format!("{base}/rxcui/{rxcui}/properties.json");
    let resp = http.get(&url).timeout(RXNORM_TIMEOUT).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let parsed = resp.json::<RxNormPropertiesApiResponse>().await.ok()?;
    let props = parsed.properties?;
    props
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            props
                .synonym
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string)
}

async fn fetch_rxcui_strength(http: &reqwest::Client, base: &str, rxcui: &str) -> Option<String> {
    let url = format!("{base}/rxcui/{rxcui}/allProperties.json");
    let resp = http
        .get(&url)
        .query(&[("prop", "attributes")])
        .timeout(RXNORM_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let parsed = resp.json::<AllPropertiesApiResponse>().await.ok()?;
    for concept in parsed
        .prop_concept_group
        .and_then(|g| g.prop_concept)
        .unwrap_or_default()
    {
        let Some(name) = concept.prop_name.as_deref().map(str::trim) else {
            continue;
        };
        if (name.eq_ignore_ascii_case("RXN_AVAILABLE_STRENGTH")
            || name.eq_ignore_ascii_case("AVAILABLE_STRENGTH"))
            && let Some(val) = concept
                .prop_value
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
        {
            return Some(val.to_string());
        }
    }
    None
}

async fn fetch_rxcui_dosage_form(
    http: &reqwest::Client,
    base: &str,
    rxcui: &str,
) -> Option<String> {
    let url = format!("{base}/rxcui/{rxcui}/related.json");
    let resp = http
        .get(&url)
        .query(&[("tty", "DF")])
        .timeout(RXNORM_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let parsed = resp.json::<RelatedApiResponse>().await.ok()?;
    for group in parsed
        .related_group
        .and_then(|g| g.concept_group)
        .unwrap_or_default()
    {
        for prop in group.concept_properties.unwrap_or_default() {
            if let Some(name) = prop
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// `GET /v1/rxnorm/image?rxcui=<digits>`
///
/// Fetches the official NLM DailyMed manufacturer label/package image for an RxCUI.
/// Strictly manufacturer label/package images by RxCUI only (no loose-pill classifier).
pub(crate) async fn rxnorm_image(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RxNormImageQuery>,
) -> Result<Response, RelayError> {
    let _session = authenticate_request(&state, &headers).await?;

    let rxcui = query.rxcui.as_deref().unwrap_or("");
    if !is_valid_rxcui(rxcui) {
        return Err(RelayError::BadRequest(
            "Invalid rxcui: must contain ASCII digits only".to_string(),
        ));
    }

    let base = state.config.dailymed_base_url.trim_end_matches('/');
    let allowed_origin = UrlOrigin::from_str(base)
        .ok_or_else(|| RelayError::Internal("Invalid DAILYMED_BASE_URL configuration".to_string()))?;

    let spls_url = format!("{base}/spls.json");
    let spls_resp = state
        .http
        .get(&spls_url)
        .query(&[("rxcui", rxcui), ("pagesize", "5"), ("page", "1")])
        .timeout(RXNORM_TIMEOUT)
        .send()
        .await
        .map_err(|e| RelayError::BadGateway(format!("Upstream DailyMed SPL lookup failed: {e}")))?;

    if spls_resp.status() == StatusCode::NOT_FOUND {
        return Err(RelayError::NotFound(
            "No official label image found for rxcui".to_string(),
        ));
    }
    if !spls_resp.status().is_success() {
        return Err(RelayError::BadGateway(format!(
            "Upstream DailyMed SPL lookup returned status {}",
            spls_resp.status()
        )));
    }

    let spls: DailyMedSplsResponse = spls_resp
        .json()
        .await
        .map_err(|e| RelayError::BadGateway(format!("Invalid DailyMed SPL response: {e}")))?;

    let setids: Vec<String> = spls
        .data
        .into_iter()
        .filter_map(|entry| {
            let id = entry.setid?.trim().to_string();
            is_valid_setid(&id).then_some(id)
        })
        .take(MAX_SPLS_TO_CHECK)
        .collect();

    if setids.is_empty() {
        return Err(RelayError::NotFound(
            "No official label image found for rxcui".to_string(),
        ));
    }

    let mut saw_upstream_error = false;
    let mut saw_invalid_media = false;

    for setid in setids {
        let media_url = format!("{base}/spls/{setid}/media.json");
        let media_resp = match state
            .http
            .get(&media_url)
            .timeout(RXNORM_TIMEOUT)
            .send()
            .await
        {
            Ok(resp) if resp.status() == StatusCode::NOT_FOUND => continue,
            Ok(resp) if resp.status().is_success() => resp,
            _ => {
                saw_upstream_error = true;
                continue;
            }
        };

        let parsed: DailyMedMediaResponse = match media_resp.json().await {
            Ok(p) => p,
            Err(_) => {
                saw_upstream_error = true;
                continue;
            }
        };

        let media_items = parsed
            .data
            .map(|d| d.media)
            .unwrap_or_default()
            .into_iter()
            .take(MAX_MEDIA_ITEMS_PER_SPL);

        for item in media_items {
            // If DailyMed declares a mime_type, skip non-image or disallowed types
            // (such as XML, PDF, SVG, GIF) without treating them as an upstream error.
            if let Some(declared) = item
                .mime_type
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && normalize_allowed_image_mime(declared).is_none()
            {
                continue;
            }

            let Some(raw_url) = item.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };

            let Ok(parsed_url) = Url::parse(raw_url) else {
                saw_invalid_media = true;
                continue;
            };
            if UrlOrigin::from_url(&parsed_url).as_ref() != Some(&allowed_origin) {
                saw_invalid_media = true;
                continue;
            }

            match fetch_bounded_image(&state.image_http, parsed_url).await {
                ImageFetchOutcome::Ok { content_type, bytes } => {
                    let mut resp = (StatusCode::OK, bytes).into_response();
                    let resp_headers = resp.headers_mut();
                    resp_headers.insert(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static(content_type),
                    );
                    resp_headers.insert(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static(IMAGE_CACHE_CONTROL),
                    );
                    resp_headers.insert(
                        header::X_CONTENT_TYPE_OPTIONS,
                        HeaderValue::from_static("nosniff"),
                    );
                    return Ok(resp);
                }
                ImageFetchOutcome::NotFound => continue,
                ImageFetchOutcome::InvalidMedia => {
                    saw_invalid_media = true;
                }
                ImageFetchOutcome::UpstreamError => {
                    saw_upstream_error = true;
                }
            }
        }
    }

    if saw_upstream_error || saw_invalid_media {
        Err(RelayError::BadGateway(
            "Upstream DailyMed label image unavailable or invalid".to_string(),
        ))
    } else {
        Err(RelayError::NotFound(
            "No official label image found for rxcui".to_string(),
        ))
    }
}

enum ImageFetchOutcome {
    Ok {
        content_type: &'static str,
        bytes: Bytes,
    },
    NotFound,
    InvalidMedia,
    UpstreamError,
}

async fn fetch_bounded_image(http: &reqwest::Client, url: Url) -> ImageFetchOutcome {
    let mut resp = match http.get(url).timeout(RXNORM_IMAGE_TIMEOUT).send().await {
        Ok(r) => r,
        Err(_) => return ImageFetchOutcome::UpstreamError,
    };

    if resp.status() == StatusCode::NOT_FOUND {
        return ImageFetchOutcome::NotFound;
    }
    if !resp.status().is_success() {
        return ImageFetchOutcome::UpstreamError;
    }

    let Some(content_type) = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(normalize_allowed_image_mime)
    else {
        return ImageFetchOutcome::InvalidMedia;
    };

    if let Some(len) = resp.content_length()
        && len > MAX_IMAGE_BYTES as u64
    {
        return ImageFetchOutcome::InvalidMedia;
    }

    let initial_cap = resp
        .content_length()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
        .min(INITIAL_IMAGE_CAPACITY_CAP);
    let mut buf = Vec::with_capacity(initial_cap);

    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if buf.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES {
                    return ImageFetchOutcome::InvalidMedia;
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => return ImageFetchOutcome::UpstreamError,
        }
    }

    if buf.is_empty() || !matches_image_magic(content_type, &buf) {
        return ImageFetchOutcome::InvalidMedia;
    }

    ImageFetchOutcome::Ok {
        content_type,
        bytes: Bytes::from(buf),
    }
}

/// Validates and parses the `ndc` query parameter (1..=3 comma-separated NDC codes).
pub fn parse_ndc_candidates(raw: Option<&str>) -> Result<Vec<String>, RelayError> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(RelayError::BadRequest(
            "Missing ndc query parameter".to_string(),
        ));
    };

    let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
    if parts.len() > MAX_NDC_CANDIDATES {
        return Err(RelayError::BadRequest(format!(
            "At most {MAX_NDC_CANDIDATES} NDC candidates are allowed"
        )));
    }

    let mut out = Vec::with_capacity(parts.len());
    let mut seen = HashSet::new();
    for part in parts {
        if !is_valid_ndc(part) {
            return Err(RelayError::BadRequest(format!(
                "Invalid NDC candidate '{part}': expected 10/11-digit or FDA/CMS hyphenated NDC"
            )));
        }
        if seen.insert(part.to_string()) {
            out.push(part.to_string());
        }
    }

    Ok(out)
}

/// Returns `true` if `candidate` is a 10/11-digit unhyphenated NDC or a standard
/// 3-segment FDA/CMS hyphenated NDC (`4-4-2`, `5-3-2`, `5-4-1`, `5-4-2`).
pub fn is_valid_ndc(candidate: &str) -> bool {
    if candidate.is_empty() {
        return false;
    }
    if !candidate
        .bytes()
        .all(|b| b.is_ascii_digit() || b == b'-')
    {
        return false;
    }
    if !candidate.contains('-') {
        return matches!(candidate.len(), 10 | 11);
    }

    let mut segments = candidate.split('-');
    let (Some(a), Some(b), Some(c), None) = (
        segments.next(),
        segments.next(),
        segments.next(),
        segments.next(),
    ) else {
        return false;
    };

    matches!(
        (a.len(), b.len(), c.len()),
        (4, 4, 2) | (5, 3, 2) | (5, 4, 1) | (5, 4, 2)
    )
}

/// Returns `true` if `input` consists strictly of 1..=20 ASCII digits.
pub fn is_valid_rxcui(input: &str) -> bool {
    !input.is_empty()
        && input.len() <= MAX_RXCUI_LEN
        && input.bytes().all(|b| b.is_ascii_digit())
}

fn is_valid_setid(input: &str) -> bool {
    !input.is_empty()
        && input.len() <= MAX_SETID_LEN
        && input
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Normalizes a `Content-Type` / MIME string to one of the allowed raster image types.
pub fn normalize_allowed_image_mime(raw: &str) -> Option<&'static str> {
    let media_type = raw.split(';').next()?.trim();
    if media_type.eq_ignore_ascii_case("image/jpeg") {
        Some("image/jpeg")
    } else if media_type.eq_ignore_ascii_case("image/png") {
        Some("image/png")
    } else if media_type.eq_ignore_ascii_case("image/webp") {
        Some("image/webp")
    } else {
        None
    }
}

/// Verifies file header magic bytes match the declared allowed image MIME type.
pub fn matches_image_magic(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/jpeg" => bytes.len() >= 3 && bytes[0..3] == [0xFF, 0xD8, 0xFF],
        "image/png" => {
            bytes.len() >= 8 && bytes[0..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
        }
        "image/webp" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

fn percent_encode_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_rxcui_strictly_ascii_digits() {
        assert!(is_valid_rxcui("29046"));
        assert!(is_valid_rxcui("0"));
        assert!(is_valid_rxcui("12345678901234567890"));
        assert!(!is_valid_rxcui(""));
        assert!(!is_valid_rxcui("123456789012345678901"));
        assert!(!is_valid_rxcui(" 29046 "));
        assert!(!is_valid_rxcui("29046/foo"));
        assert!(!is_valid_rxcui("../29046"));
        assert!(!is_valid_rxcui("29046?x=1"));
        assert!(!is_valid_rxcui("29046a"));
        assert!(!is_valid_rxcui("٢٩٠٤٦")); // Arabic-Indic digits rejected
    }

    #[test]
    fn validates_ndc_formats_and_comma_lists() {
        // Valid 10/11-digit & standard FDA/CMS hyphenated formats
        assert!(is_valid_ndc("0069040001"));
        assert!(is_valid_ndc("00069040001"));
        assert!(is_valid_ndc("0069-0400-01")); // 4-4-2
        assert!(is_valid_ndc("00069-400-01")); // 5-3-2
        assert!(is_valid_ndc("00069-0400-1")); // 5-4-1
        assert!(is_valid_ndc("00069-0400-01")); // 5-4-2

        // Invalid formats
        assert!(!is_valid_ndc(""));
        assert!(!is_valid_ndc("123456789")); // 9 digits
        assert!(!is_valid_ndc("123456789012")); // 12 digits
        assert!(!is_valid_ndc("0069-0400")); // 2 segments
        assert!(!is_valid_ndc("006-0400-01")); // 3-4-2
        assert!(!is_valid_ndc("0069--0400-01"));
        assert!(!is_valid_ndc("-0069-0400-01"));
        assert!(!is_valid_ndc("0069-0400-01/.."));
        assert!(!is_valid_ndc("006904000a"));

        // Comma-separated parsing + cap + dedup
        let parsed = parse_ndc_candidates(Some(" 00069040001 , 0069-0400-01 , 00069040001 ")).unwrap();
        assert_eq!(parsed, vec!["00069040001", "0069-0400-01"]);

        assert!(parse_ndc_candidates(None).is_err());
        assert!(parse_ndc_candidates(Some("   ")).is_err());
        assert!(parse_ndc_candidates(Some("00069040001,")).is_err());
        assert!(
            parse_ndc_candidates(Some("00069040001,00069040002,00069040003,00069040004"))
                .is_err()
        );
    }

    #[test]
    fn normalizes_image_mimes_and_checks_magic_bytes() {
        assert_eq!(
            normalize_allowed_image_mime("image/jpeg; charset=binary"),
            Some("image/jpeg")
        );
        assert_eq!(normalize_allowed_image_mime("IMAGE/PNG"), Some("image/png"));
        assert_eq!(normalize_allowed_image_mime("image/webp"), Some("image/webp"));
        assert_eq!(normalize_allowed_image_mime("image/svg+xml"), None);
        assert_eq!(normalize_allowed_image_mime("image/gif"), None);
        assert_eq!(normalize_allowed_image_mime("text/html"), None);

        assert!(matches_image_magic("image/jpeg", &[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(!matches_image_magic("image/jpeg", b"<html>nope</html>"));
        assert!(matches_image_magic(
            "image/png",
            &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00]
        ));
        assert!(!matches_image_magic("image/png", &[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(matches_image_magic("image/webp", b"RIFF\x24\x00\x00\x00WEBPVP8 "));
        assert!(!matches_image_magic("image/webp", b"RIFF\x24\x00\x00\x00AVI LIST"));
    }

    #[test]
    fn url_origin_matches_default_ports_and_rejects_cross_origin() {
        let base = UrlOrigin::from_str("https://dailymed.nlm.nih.gov/dailymed/services/v2").unwrap();
        let img = UrlOrigin::from_str("https://dailymed.nlm.nih.gov:443/dailymed/image.cfm?a=1").unwrap();
        let evil_host = UrlOrigin::from_str("https://evil.example/image.jpg").unwrap();
        let evil_scheme = UrlOrigin::from_str("http://dailymed.nlm.nih.gov/image.jpg").unwrap();
        let evil_port = UrlOrigin::from_str("https://dailymed.nlm.nih.gov:8443/image.jpg").unwrap();

        assert_eq!(base, img);
        assert_ne!(base, evil_host);
        assert_ne!(base, evil_scheme);
        assert_ne!(base, evil_port);
        assert!(UrlOrigin::from_str("file:///etc/passwd").is_none());
    }
}
