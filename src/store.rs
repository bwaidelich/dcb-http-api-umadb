//! UmaDB, spoken to over gRPC, in the terms of the DCB HTTP API.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use umadb_client::{AsyncUmaDbClient, UmaDbClient};
use umadb_dcb::{
    DcbAppendCondition, DcbError, DcbEvent, DcbEventStoreAsync, DcbQuery, DcbQueryItem, DcbSequencedEvent,
};
use uuid::Uuid;

use crate::message::{AppendCondition, Event, Position, Query, SequencedEvent, is_media_type};

/// UmaDB has no field for the content type, so it is kept in the metadata
/// under this key.
pub const CONTENT_TYPE_KEY: &str = "content-type";

/// What the UmaDB client accepts in one gRPC message. An event that just fits
/// into an append would be too large to be read again, so events have to stay
/// below it with everything a read adds.
const MAX_EVENT: usize = 4 * 1024 * 1024 - 256;

#[derive(Debug)]
pub enum StoreError {
    /// The append condition failed. Nothing was written.
    ConditionFailed,
    /// UmaDB cannot take the events. Nothing was written.
    Invalid(String),
    TooLarge(String),
    /// UmaDB failed or cannot be reached. For an append, the outcome is unknown.
    Unavailable(String),
}

impl From<DcbError> for StoreError {
    fn from(error: DcbError) -> Self {
        match error {
            DcbError::IntegrityError(_) => Self::ConditionFailed,
            DcbError::InvalidArgument(reason) if reason.contains("too large") => Self::TooLarge(reason),
            DcbError::InvalidArgument(reason) => Self::Invalid(reason),
            // UmaDB refuses such a message before it looks at it.
            DcbError::Io(error) if error.to_string().contains("decoded message length too large") => {
                Self::TooLarge("the request is too large for UmaDB".into())
            }
            other => Self::Unavailable(other.to_string()),
        }
    }
}

pub struct Connection {
    pub url: String,
    pub api_key: Option<String>,
    pub ca_path: Option<String>,
    pub timeout: Duration,
}

pub struct UmaDb {
    client: AsyncUmaDbClient,
    timeout: Duration,
}

/// A page of large events ends early, so that it fits into memory.
const PAGE_BYTES: usize = 16 * 1024 * 1024;

/// Which events to read, and how many at most.
pub struct Selection {
    pub query: Option<Query>,
    pub after: Option<Position>,
    pub backwards: bool,
    pub limit: u32,
}

impl UmaDb {
    pub async fn connect(connection: Connection) -> Result<Self, StoreError> {
        let mut client = UmaDbClient::new(connection.url);
        if let Some(api_key) = connection.api_key {
            client = client.api_key(api_key);
        }
        if let Some(ca_path) = connection.ca_path {
            client = client.ca_path(ca_path);
        }
        let client = bounded(connection.timeout, client.connect_async()).await?;
        Ok(Self { client, timeout: connection.timeout })
    }

    pub async fn version(&self) -> Option<String> {
        self.client.get_server_info().await.ok().map(|info| info.version)
    }

    pub async fn head(&self) -> Result<Option<Position>, StoreError> {
        Ok(bounded(self.timeout, self.client.head()).await?.map(Position))
    }

    /// The events, and whether more match.
    pub async fn read(&self, selection: Selection) -> Result<(Vec<SequencedEvent>, bool), StoreError> {
        let Selection { query, after, backwards, limit } = selection;
        // UmaDB would read the first event here, although it is not before itself.
        if backwards && after == Some(Position(1)) {
            return Ok((Vec::new(), false));
        }
        let read = async {
            let after = after.map(|position| position.0);
            let mut response = self.client.read(query_of(query), backwards, after, Some(limit + 1)).await?;
            let mut events = Vec::new();
            let mut bytes = 0;
            while let Some(event) = response.next().await {
                let event = event?;
                if events.len() == limit as usize || bytes >= PAGE_BYTES {
                    return Ok((events, true));
                }
                bytes += encoded_size(&event.event);
                events.push(sequenced(event));
            }
            Ok((events, false))
        };
        bounded(self.timeout, read).await
    }

    pub async fn append(&self, events: Vec<Event>, condition: Option<AppendCondition>) -> Result<Position, StoreError> {
        let events = events.into_iter().map(to_umadb).collect::<Result<_, _>>()?;
        let condition = condition.map(|condition| {
            DcbAppendCondition::new(query_of(Some(condition.fail_if_events_match)).unwrap_or_default())
                .after(condition.after.map(|position| position.0))
        });
        Ok(Position(bounded(self.timeout, self.client.append(events, condition, None)).await?))
    }

    /// Past events after the position, then new ones. The stream ends only if
    /// UmaDB ends it, or after an error.
    pub async fn subscribe(
        &self,
        query: Option<Query>,
        after: Option<Position>,
    ) -> Result<impl Stream<Item = Result<SequencedEvent, StoreError>> + Send + use<>, StoreError> {
        let subscription = self.client.subscribe(query_of(query), after.map(|position| position.0));
        let events = bounded(self.timeout, subscription).await?;
        Ok(events.map(|event| event.map(sequenced).map_err(StoreError::from)))
    }
}

/// A store that went away does not always say so.
async fn bounded<T>(timeout: Duration, call: impl Future<Output = Result<T, DcbError>>) -> Result<T, StoreError> {
    match tokio::time::timeout(timeout, call).await {
        Ok(result) => Ok(result?),
        Err(_) => Err(StoreError::Unavailable(format!("no answer within {timeout:?}"))),
    }
}

/// To UmaDB, no query and a query without items both match every event.
fn query_of(query: Option<Query>) -> Option<DcbQuery> {
    match query {
        None | Some(Query::All) => None,
        Some(Query::Items(items)) => Some(DcbQuery::with_items(
            items.into_iter().map(|item| DcbQueryItem::new().types(item.types).tags(item.tags)),
        )),
    }
}

fn to_umadb(event: Event) -> Result<DcbEvent, StoreError> {
    // UmaDB keeps the number, not its spelling, so any other would change.
    let uuid = event
        .id
        .map(|id| match Uuid::parse_str(&id) {
            Ok(uuid) if uuid.to_string() == id => Ok(uuid),
            _ => Err(StoreError::Invalid(format!("UmaDB needs lowercase, hyphenated UUIDs as ids, not {id:?}"))),
        })
        .transpose()?;
    if event.metadata.contains_key(CONTENT_TYPE_KEY) {
        let reason = format!("the metadata key {CONTENT_TYPE_KEY} is reserved, use contentType");
        return Err(StoreError::Invalid(reason));
    }
    let content_type = event.content_type.map(|value| (CONTENT_TYPE_KEY.to_string(), value));
    let mut converted = DcbEvent::new().event_type(event.event_type).tags(event.tags).data(event.data);
    converted.uuid = uuid;
    converted.metadata = event.metadata.into_iter().chain(content_type).collect();
    if encoded_size(&converted) > MAX_EVENT {
        return Err(StoreError::TooLarge("an event is too large for UmaDB".into()));
    }
    Ok(converted)
}

/// The most bytes the event can take in a gRPC message.
fn encoded_size(event: &DcbEvent) -> usize {
    // A field's tag and length take at most 11 bytes, an entry of the metadata has three.
    let tags: usize = event.tags.iter().map(|tag| tag.len() + 11).sum();
    let metadata: usize = event.metadata.iter().map(|(key, value)| key.len() + value.len() + 33).sum();
    event.event_type.len() + event.data.len() + tags + metadata + 3 * 11 + 36
}

fn sequenced(DcbSequencedEvent { position, event, .. }: DcbSequencedEvent) -> SequencedEvent {
    let mut metadata: BTreeMap<String, String> = event.metadata.into_iter().collect();
    // Other clients of UmaDB may use the key for something else.
    let content_type = match metadata.get(CONTENT_TYPE_KEY) {
        Some(value) if is_media_type(value) => metadata.remove(CONTENT_TYPE_KEY),
        _ => None,
    };
    SequencedEvent {
        position: Position(position),
        event: Event {
            event_type: event.event_type,
            tags: event.tags,
            data: event.data,
            id: event.uuid.map(|uuid| uuid.to_string()),
            content_type,
            metadata,
        },
    }
}
