Waitline simulation results against closed-form queueing theory: each row is one metric, with the theoretical value, the simulated mean over replications, its 95% half-width and the deviation in standard errors.
Regenerate with `cargo run --release --example theory_table 2>/dev/null > body.md` and put these two lines above it (the pass rule is in `tests/theory.rs`: within 2 half-widths and half-width at most 2% of theory, or 0.005 for fractions).

| case | metric | theory | simulated | 95% half-width | deviation (se) | pass |
|---|---|---:|---:|---:|---:|:-:|
| M/M/1 rho=0.5 | server.utilization | 0.50000 | 0.49991 | 0.00066 | -0.27 | yes |
| M/M/1 rho=0.5 | server.wait.mean | 1.00000 | 0.99828 | 0.00532 | -0.64 | yes |
| M/M/1 rho=0.5 | customer.time_in_system.mean | 2.00000 | 1.99813 | 0.00594 | -0.63 | yes |
| M/M/1 rho=0.5 | server.queue_length.avg | 0.50000 | 0.49915 | 0.00285 | -0.59 | yes |
| M/M/1 rho=0.5 | customer.wip | 1.00000 | 0.99906 | 0.00337 | -0.55 | yes |
| M/M/1 rho=0.8 | server.utilization | 0.80000 | 0.79998 | 0.00043 | -0.07 | yes |
| M/M/1 rho=0.8 | server.wait.mean | 4.00000 | 4.00411 | 0.01644 | +0.50 | yes |
| M/M/1 rho=0.8 | customer.time_in_system.mean | 5.00000 | 5.00417 | 0.01663 | +0.50 | yes |
| M/M/1 rho=0.8 | server.queue_length.avg | 3.20000 | 3.20311 | 0.01389 | +0.44 | yes |
| M/M/1 rho=0.8 | customer.wip | 4.00000 | 4.00310 | 0.01423 | +0.43 | yes |
| M/M/1 rho=0.95 | server.utilization | 0.95000 | 0.95032 | 0.00020 | +3.22 | yes |
| M/M/1 rho=0.95 | server.wait.mean | 19.00000 | 19.13251 | 0.10547 | +2.49 | yes |
| M/M/1 rho=0.95 | customer.time_in_system.mean | 20.00000 | 20.13255 | 0.10553 | +2.49 | yes |
| M/M/1 rho=0.95 | server.queue_length.avg | 18.05000 | 18.18142 | 0.10159 | +2.57 | yes |
| M/M/1 rho=0.95 | customer.wip | 19.00000 | 19.13174 | 0.10172 | +2.57 | yes |
| M/M/1 distributions rho=0.8 | customer.time_in_system.p50 | 3.46574 | 3.46616 | 0.00547 | +0.16 | yes |
| M/M/1 distributions rho=0.8 | server.wait.p50 | 2.35002 | 2.35062 | 0.00548 | +0.22 | yes |
| M/M/1 distributions rho=0.8 | customer.time_in_system.p90 | 11.51293 | 11.51700 | 0.02619 | +0.31 | yes |
| M/M/1 distributions rho=0.8 | server.wait.p90 | 10.39721 | 10.40106 | 0.02610 | +0.29 | yes |
| M/M/1 distributions rho=0.8 | customer.time_in_system.p99 | 23.02585 | 23.02826 | 0.08924 | +0.05 | yes |
| M/M/1 distributions rho=0.8 | server.wait.p99 | 21.91013 | 21.91412 | 0.08897 | +0.09 | yes |
| M/M/2 | server.utilization | 0.80000 | 0.80003 | 0.00025 | +0.26 | yes |
| M/M/2 | server.wait.mean | 1.77778 | 1.77884 | 0.00519 | +0.41 | yes |
| M/M/2 | server.queue_length.avg | 2.84444 | 2.84618 | 0.00863 | +0.40 | yes |
| M/M/5 | server.utilization | 0.80000 | 0.80004 | 0.00028 | +0.25 | yes |
| M/M/5 | server.wait.mean | 0.55411 | 0.55510 | 0.00191 | +1.03 | yes |
| M/M/5 | server.queue_length.avg | 2.21645 | 2.22060 | 0.00783 | +1.05 | yes |
| M/G/1 constant | server.utilization | 0.70000 | 0.69999 | 0.00025 | -0.07 | yes |
| M/G/1 constant | server.wait.mean | 1.16667 | 1.16642 | 0.00225 | -0.22 | yes |
| M/G/1 constant | customer.time_in_system.mean | 2.16667 | 2.16642 | 0.00225 | -0.22 | yes |
| M/G/1 erlang(1,4) | server.utilization | 0.70000 | 0.69995 | 0.00028 | -0.32 | yes |
| M/G/1 erlang(1,4) | server.wait.mean | 1.45833 | 1.45763 | 0.00344 | -0.40 | yes |
| M/G/1 erlang(1,4) | customer.time_in_system.mean | 2.45833 | 2.45758 | 0.00351 | -0.42 | yes |
| M/G/1 uniform(0.5,1.5) | server.utilization | 0.70000 | 0.70009 | 0.00026 | +0.71 | yes |
| M/G/1 uniform(0.5,1.5) | server.wait.mean | 1.26389 | 1.26453 | 0.00256 | +0.50 | yes |
| M/G/1 uniform(0.5,1.5) | customer.time_in_system.mean | 2.26389 | 2.26468 | 0.00260 | +0.60 | yes |
| M/G/1 tri(0.5,0.8,1.7) | server.utilization | 0.70000 | 0.70008 | 0.00025 | +0.59 | yes |
| M/G/1 tri(0.5,0.8,1.7) | server.wait.mean | 1.24250 | 1.24296 | 0.00249 | +0.36 | yes |
| M/G/1 tri(0.5,0.8,1.7) | customer.time_in_system.mean | 2.24250 | 2.24308 | 0.00252 | +0.46 | yes |
| M/G/1 lognormal(1,1) | server.utilization | 0.70000 | 0.69985 | 0.00037 | -0.78 | yes |
| M/G/1 lognormal(1,1) | server.wait.mean | 2.33333 | 2.33237 | 0.00774 | -0.25 | yes |
| M/G/1 lognormal(1,1) | customer.time_in_system.mean | 3.33333 | 3.33217 | 0.00800 | -0.29 | yes |
| M/G/1 gamma(0.5,2) | server.utilization | 0.70000 | 0.69943 | 0.00041 | -2.75 | yes |
| M/G/1 gamma(0.5,2) | server.wait.mean | 3.50000 | 3.48632 | 0.01195 | -2.27 | yes |
| M/G/1 gamma(0.5,2) | customer.time_in_system.mean | 4.50000 | 4.48552 | 0.01221 | -2.35 | yes |
| M/G/1 gamma(3,1/3) | server.utilization | 0.70000 | 0.69999 | 0.00029 | -0.04 | yes |
| M/G/1 gamma(3,1/3) | server.wait.mean | 1.55556 | 1.55655 | 0.00365 | +0.54 | yes |
| M/G/1 gamma(3,1/3) | customer.time_in_system.mean | 2.55556 | 2.55656 | 0.00372 | +0.53 | yes |
| M/G/1 weibull(1.5,1) | server.utilization | 0.70000 | 0.70013 | 0.00025 | +1.04 | yes |
| M/G/1 weibull(1.5,1) | server.wait.mean | 1.53873 | 1.54026 | 0.00322 | +0.95 | yes |
| M/G/1 weibull(1.5,1) | customer.time_in_system.mean | 2.44147 | 2.44324 | 0.00331 | +1.06 | yes |
| M/G/1 weibull(0.7,1) | server.utilization | 0.70000 | 0.70009 | 0.00046 | +0.39 | yes |
| M/G/1 weibull(0.7,1) | server.wait.mean | 4.63519 | 4.63856 | 0.01896 | +0.35 | yes |
| M/G/1 weibull(0.7,1) | customer.time_in_system.mean | 5.90102 | 5.90455 | 0.01938 | +0.36 | yes |
| M/M/1/K K=5 | balked fraction | 0.12602 | 0.12613 | 0.00026 | +0.80 | yes |
| M/M/1/K K=5 | server.utilization | 0.78658 | 0.78675 | 0.00034 | +0.98 | yes |
| M/M/1/K K=5 | server.queue_length.avg | 1.40820 | 1.40935 | 0.00171 | +1.33 | yes |
| M/M/1/K K=5 | server.wait.mean | 1.79029 | 1.79178 | 0.00216 | +1.37 | yes |
| M/M/3/3 Erlang B | blocking fraction | 0.28217 | 0.28212 | 0.00013 | -0.67 | yes |
| M/M/3/3 Erlang B | server.utilization | 0.59819 | 0.59820 | 0.00013 | +0.17 | yes |
| M/M/1+M reneging | reneged fraction | 0.29808 | 0.29807 | 0.00027 | -0.09 | yes |
| M/M/1+M reneging | server.queue_length.avg | 1.78849 | 1.78865 | 0.00219 | +0.15 | yes |
| M/M/1+M reneging | server.utilization | 0.84230 | 0.84237 | 0.00025 | +0.53 | yes |
| M/M/1 priority (Cobham) | wait_hi.mean | 1.14286 | 1.14274 | 0.00125 | -0.19 | yes |
| M/M/1 priority (Cobham) | wait_lo.mean | 5.71429 | 5.71437 | 0.01856 | +0.01 | yes |
| M/M/1 priority (Cobham) | server.wait.mean | 4.00000 | 3.99964 | 0.01189 | -0.06 | yes |
| Jackson tandem + feedback | st1.utilization | 0.57143 | 0.57176 | 0.00039 | +1.71 | yes |
| Jackson tandem + feedback | st2.utilization | 0.71429 | 0.71432 | 0.00046 | +0.14 | yes |
| Jackson tandem + feedback | st1.queue_length.avg | 0.76190 | 0.76354 | 0.00220 | +1.47 | yes |
| Jackson tandem + feedback | st2.queue_length.avg | 1.78571 | 1.78642 | 0.00752 | +0.19 | yes |
| Jackson tandem + feedback | customer.time_in_system.mean | 7.66667 | 7.67055 | 0.01696 | +0.45 | yes |
| M/M/inf | customer.wip | 5.00000 | 4.99958 | 0.00164 | -0.50 | yes |
| M/M/inf | customer.time_in_system.mean | 1.00000 | 0.99997 | 0.00024 | -0.21 | yes |
| M/M/inf | server.utilization | 0.00500 | 0.00500 | 0.00000 | -0.50 | yes |
| M/M/inf | busy_seen.mean | 5.00000 | 4.99970 | 0.00173 | -0.35 | yes |
| M/M/inf | busy_seen.sd | 2.23607 | 2.23600 | 0.00116 | -0.11 | yes |
| Non-homogeneous Poisson | arrivals per replication (mean) | 260.00000 | 260.02627 | 0.15890 | +0.32 | yes |
| Non-homogeneous Poisson | arrivals per replication (variance) | 260.00000 | 262.89046 | 3.60692 | +1.57 | yes |
| LIFO vs FIFO M/M/1 rho=0.8 | server.wait.mean (fifo) | 4.00000 | 4.00281 | 0.01120 | +0.50 | yes |
| LIFO vs FIFO M/M/1 rho=0.8 | server.wait.mean (lifo) | 4.00000 | 4.00229 | 0.01086 | +0.42 | yes |
| LIFO vs FIFO M/M/1 rho=0.8 | server.wait.sd (fifo) | 4.89898 | 4.90514 | 0.01863 | +0.66 | yes |
| LIFO vs FIFO M/M/1 rho=0.8 | sd(lifo) - sd(fifo) > 0 | 0.00000 | 8.68244 | 0.07187 | +239.69 | yes |
| Capacity schedule (exact) | job.arrived | 6.00000 | 6.00000 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | server.served | 6.00000 | 6.00000 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | server.wait.count | 6.00000 | 6.00000 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | server.wait.mean | 1.75000 | 1.75000 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | server.wait.min | 0.00000 | 0.00000 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | server.wait.max | 2.50000 | 2.50000 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | job.time_in_system.mean | 4.75000 | 4.75000 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | job.time_in_system.max | 5.50000 | 5.50000 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | server.utilization | 0.35294 | 0.35294 | 0.00000 | +0.00 | yes |
| Capacity schedule (exact) | server.queue_length.max | 3.00000 | 3.00000 | 0.00000 | +0.00 | yes |
| Run until done (500 jobs) | finish_time mean | 1500.00000 | 1499.99442 | 0.12616 | -0.09 | yes |
| Run until done (500 jobs) | finish_time variance | 166.66667 | 165.71442 | 2.30994 | -0.81 | yes |
| 95% CI calibration (400 experiments) | coverage of mean time_in_system | 0.95000 | 0.96250 | 0.02136 | +1.15 | yes |

95 of 95 comparisons pass.
