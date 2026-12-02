use vercel_runtime::{run, service_fn, Error};

#[tokio::main]
async fn main() -> Result<(), Error> {
    run(service_fn(ferric_chess::serverless::handler)).await
}
