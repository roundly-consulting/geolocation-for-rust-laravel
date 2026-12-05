use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("branches", |table| {
            table.id();
            table.string("name");
            table.double("latitude").nullable();
            table.double("longitude").nullable();
        })
        .await
}
