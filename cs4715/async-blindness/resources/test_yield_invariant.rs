use std::future::Future;

async fn suspend() {}

async fn suspend_returning(n: usize) -> usize { n }

async fn test_single_owned_across_yield() {
    let data = vec![1, 2, 3];
    suspend().await;
    let _ = data;
}

async fn test_multiple_owned_types() {
    let s = String::from("hello");
    let v = vec![1u8, 2, 3];
    let n = 42usize;
    suspend().await;
    let _ = (s, v, n);
}

async fn test_shared_ref_spanning_yield() {
    let data = vec![1, 2, 3];
    let r = &data;
    suspend().await;
    let _ = r.len();
}

async fn test_move_before_yield() {
    let x = String::from("owned");
    let y = x; 
    suspend().await;
    let _ = y;
}

async fn test_drop_before_yield() {
    let x = vec![1, 2, 3];
    drop(x);           // x: W
    let y = vec![4, 5, 6];
    suspend().await;
    let _ = y;
}


struct Job {
    input:  Vec<u8>,
    output: Vec<u8>,
    name:   String,
}

async fn test_struct_across_yield() {
    let job = Job {
        input:  vec![1, 2, 3],
        output: Vec::new(),
        name:   String::from("test"),
    };
    suspend().await;
    let _ = job.input.len() + job.output.len() + job.name.len();
}

async fn test_multiple_sequential_yields() {
    let a = String::from("a");
    suspend().await;
    let b = String::from("b");
    suspend().await;
    let c = String::from("c");
    suspend().await;
    let _ = (a, b, c);
}

async fn test_conditional_yield(flag: bool) {
    let data = vec![1, 2, 3];
    if flag {
        suspend().await;
    } else {
        suspend().await;
    }
    let _ = data;
}

async fn mutate_in_place(v: &mut Vec<i32>) {
    v.push(0);
    suspend().await;
    v.push(1);
}

async fn test_mut_ref_param() {
    let mut data = vec![1, 2, 3];
    mutate_in_place(&mut data).await;
    let _ = data;
}

fn test_async_move_block(data: Vec<i32>, label: String) -> impl Future<Output = usize> {
    async move {
        suspend().await;
        data.len() + label.len()
    }
}

fn test_async_move_multi_yield(data: Vec<i32>) -> impl Future<Output = usize> {
    async move {
        suspend().await;
        let n = data.len();
        suspend().await;
        n
    }
}

async fn test_loop_no_capability_change() {
    let data = vec![1, 2, 3];
    let mut i = 0usize;
    loop {
        suspend().await;
        i += 1;
        if i >= 5 { break; }
    }
    let _ = data;
}

async fn test_loop_drop_and_reinit() {
    let mut current = String::from("v0");
    let mut count = 0usize;
    loop {
        suspend().await;
        drop(current);
        count += 1;
        if count >= 3 { break; }
        current = String::from("next");
    }
}


async fn test_loop_with_result() {
    let inputs = vec![1usize, 2, 3, 4, 5];
    let mut sum = 0usize;
    for &x in &inputs {
        let doubled = suspend_returning(x * 2).await;
        sum += doubled;
    }
    let _ = sum;
}

async fn test_nested_outer() {
    let outer_data = vec![10, 20, 30];
    let n = test_async_move_block(outer_data, String::from("label")).await;
    let more = vec![1, 2, 3];
    suspend().await;
    let _ = (n, more);
}

fn main() {}
