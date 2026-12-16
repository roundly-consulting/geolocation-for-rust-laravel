use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("branches", |table| {
            table.id();
            table.string("name");
            table.double("latitude").nullable();
            table.double("longitude").nullable();
        })
        .await
}
