use crate::{
    backend::pool::{Queue, Worker},
    sources::Currency,
};
use std::sync::mpsc;

#[test]
fn shared_workers_rotate_currency_queues_without_consuming_reserved_workers() {
    let (sender, receiver) = mpsc::sync_channel(Currency::ALL.len() * 2);
    let mut queue = Queue::new(2);
    for currency in Currency::ALL {
        for _ in 0..2 {
            let sender = sender.clone();
            queue
                .push(
                    currency,
                    Box::new(move || sender.send(currency).expect("mock result")),
                )
                .expect("bounded enqueue");
        }
    }
    for _ in 0..2 {
        for currency in Currency::ALL {
            queue.pop(Worker::Shared).expect("shared task")();
            assert_eq!(
                receiver.try_recv().expect("selected currency"),
                currency,
                "shared workers rotate after each task"
            );
        }
    }
    assert!(queue.pop(Worker::Shared).is_none(), "empty shared queues");
    queue
        .push(Currency::Usd, Box::new(|| {}))
        .expect("USD enqueue");
    assert!(
        queue.pop(Worker::Dedicated(Currency::Krw)).is_none(),
        "KRW worker never takes stalled USD work"
    );
    assert!(
        queue.pop(Worker::Dedicated(Currency::Usd)).is_some(),
        "USD worker consumes only its own queue"
    );
}

#[test]
fn queue_overflow_and_shutdown_reject_submission_without_blocking() {
    let mut queue = Queue::new(1);
    queue
        .push(Currency::Usd, Box::new(|| {}))
        .expect("first task");
    assert_eq!(
        queue.push(Currency::Usd, Box::new(|| {})),
        Err("fiat currency queue is full"),
        "per-currency capacity enforced"
    );
    queue
        .push(Currency::Krw, Box::new(|| {}))
        .expect("full USD queue cannot block KRW submission");
    queue.closed = true;
    assert_eq!(
        queue.push(Currency::Eur, Box::new(|| {})),
        Err("fiat worker pool stopped"),
        "closed queue rejects work"
    );
    assert!(
        queue.pop(Worker::Dedicated(Currency::Usd)).is_some(),
        "shutdown retains queued tasks for drain"
    );
    assert!(
        queue.pop(Worker::Dedicated(Currency::Krw)).is_some(),
        "shutdown drains every lane"
    );
}
