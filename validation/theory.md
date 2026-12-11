Waitline simulation results against closed-form queueing theory: each row is one metric, with the theoretical value, the simulated mean over replications, its 95% half-width and the deviation in standard errors.
Regenerate with `cargo run --release --example theory_table 2>/dev/null > body.md` and put these two lines above it (the pass rule is in `tests/theory.rs`: within 2 half-widths and half-width at most 2% of theory, or 0.005 for fractions).

| case | metric | theory | simulated | 95% half-width | deviation (se) | pass |
|---|---|---:|---:|---:|---:|:-:|
| M/M/1 rho=0.5 | server.utilization | 0.50000 | 0.50003 | 0.00068 | +0.07 | yes |
| M/M/1 rho=0.5 | server.wait.mean | 1.00000 | 0.99942 | 0.00554 | -0.21 | yes |
| M/M/1 rho=0.5 | customer.time_in_system.mean | 2.00000 | 1.99998 | 0.00623 | -0.01 | yes |
| M/M/1 rho=0.5 | server.queue_length.avg | 0.50000 | 0.49949 | 0.00302 | -0.33 | yes |
| M/M/1 rho=0.5 | customer.wip | 1.00000 | 0.99952 | 0.00359 | -0.27 | yes |
| M/M/1 rho=0.8 | server.utilization | 0.80000 | 0.79996 | 0.00041 | -0.17 | yes |
| M/M/1 rho=0.8 | server.wait.mean | 4.00000 | 3.99604 | 0.01608 | -0.49 | yes |
| M/M/1 rho=0.8 | customer.time_in_system.mean | 5.00000 | 4.99604 | 0.01631 | -0.48 | yes |
| M/M/1 rho=0.8 | server.queue_length.avg | 3.20000 | 3.19673 | 0.01335 | -0.49 | yes |
| M/M/1 rho=0.8 | customer.wip | 4.00000 | 3.99670 | 0.01367 | -0.48 | yes |
| M/M/1 rho=0.95 | server.utilization | 0.95000 | 0.94993 | 0.00017 | -0.83 | yes |
| M/M/1 rho=0.95 | server.wait.mean | 19.00000 | 18.94041 | 0.09765 | -1.21 | yes |
| M/M/1 rho=0.95 | customer.time_in_system.mean | 20.00000 | 19.94035 | 0.09770 | -1.21 | yes |
| M/M/1 rho=0.95 | server.queue_length.avg | 18.05000 | 17.99329 | 0.09382 | -1.20 | yes |
| M/M/1 rho=0.95 | customer.wip | 19.00000 | 18.94322 | 0.09393 | -1.20 | yes |
| M/M/1 distributions rho=0.8 | customer.time_in_system.p50 | 3.46574 | 3.47119 | 0.00623 | +1.74 | yes |
| M/M/1 distributions rho=0.8 | server.wait.p50 | 2.35002 | 2.35564 | 0.00615 | +1.81 | yes |
| M/M/1 distributions rho=0.8 | customer.time_in_system.p90 | 11.51293 | 11.54175 | 0.02609 | +2.19 | yes |
| M/M/1 distributions rho=0.8 | server.wait.p90 | 10.39721 | 10.42525 | 0.02609 | +2.13 | yes |
| M/M/1 distributions rho=0.8 | customer.time_in_system.p99 | 23.02585 | 23.13223 | 0.09293 | +2.27 | yes |
| M/M/1 distributions rho=0.8 | server.wait.p99 | 21.91013 | 22.01411 | 0.09331 | +2.21 | yes |
| M/M/2 | server.utilization | 0.80000 | 0.80008 | 0.00028 | +0.57 | yes |
| M/M/2 | server.wait.mean | 1.77778 | 1.78051 | 0.00491 | +1.10 | yes |
| M/M/2 | server.queue_length.avg | 2.84444 | 2.84878 | 0.00812 | +1.06 | yes |
| M/M/5 | server.utilization | 0.80000 | 0.79988 | 0.00025 | -0.93 | yes |
| M/M/5 | server.wait.mean | 0.55411 | 0.55463 | 0.00192 | +0.53 | yes |
| M/M/5 | server.queue_length.avg | 2.21645 | 2.21822 | 0.00789 | +0.44 | yes |
| M/G/1 constant | server.utilization | 0.70000 | 0.70021 | 0.00023 | +1.82 | yes |
| M/G/1 constant | server.wait.mean | 1.16667 | 1.16755 | 0.00237 | +0.74 | yes |
| M/G/1 constant | customer.time_in_system.mean | 2.16667 | 2.16755 | 0.00237 | +0.74 | yes |
| M/G/1 erlang(1,4) | server.utilization | 0.70000 | 0.70025 | 0.00028 | +1.76 | yes |
| M/G/1 erlang(1,4) | server.wait.mean | 1.45833 | 1.45979 | 0.00356 | +0.81 | yes |
| M/G/1 erlang(1,4) | customer.time_in_system.mean | 2.45833 | 2.45984 | 0.00364 | +0.82 | yes |
| M/G/1 uniform(0.5,1.5) | server.utilization | 0.70000 | 0.70019 | 0.00025 | +1.52 | yes |
| M/G/1 uniform(0.5,1.5) | server.wait.mean | 1.26389 | 1.26474 | 0.00267 | +0.63 | yes |
| M/G/1 uniform(0.5,1.5) | customer.time_in_system.mean | 2.26389 | 2.26471 | 0.00270 | +0.61 | yes |
| M/G/1 tri(0.5,0.8,1.7) | server.utilization | 0.70000 | 0.70019 | 0.00025 | +1.53 | yes |
| M/G/1 tri(0.5,0.8,1.7) | server.wait.mean | 1.24250 | 1.24332 | 0.00262 | +0.62 | yes |
| M/G/1 tri(0.5,0.8,1.7) | customer.time_in_system.mean | 2.24250 | 2.24329 | 0.00264 | +0.60 | yes |
| M/G/1 lognormal(1,1) | server.utilization | 0.70000 | 0.70010 | 0.00037 | +0.52 | yes |
| M/G/1 lognormal(1,1) | server.wait.mean | 2.33333 | 2.33622 | 0.00785 | +0.73 | yes |
| M/G/1 lognormal(1,1) | customer.time_in_system.mean | 3.33333 | 3.33605 | 0.00810 | +0.67 | yes |
| M/G/1 gamma(0.5,2) | server.utilization | 0.70000 | 0.70027 | 0.00043 | +1.25 | yes |
| M/G/1 gamma(0.5,2) | server.wait.mean | 3.50000 | 3.50981 | 0.01282 | +1.52 | yes |
| M/G/1 gamma(0.5,2) | customer.time_in_system.mean | 4.50000 | 4.50989 | 0.01316 | +1.49 | yes |
| M/G/1 gamma(3,1/3) | server.utilization | 0.70000 | 0.70023 | 0.00029 | +1.59 | yes |
| M/G/1 gamma(3,1/3) | server.wait.mean | 1.55556 | 1.55818 | 0.00339 | +1.54 | yes |
| M/G/1 gamma(3,1/3) | customer.time_in_system.mean | 2.55556 | 2.55821 | 0.00348 | +1.51 | yes |
| M/G/1 weibull(1.5,1) | server.utilization | 0.70000 | 0.70018 | 0.00029 | +1.23 | yes |
| M/G/1 weibull(1.5,1) | server.wait.mean | 1.53873 | 1.53997 | 0.00365 | +0.68 | yes |
| M/G/1 weibull(1.5,1) | customer.time_in_system.mean | 2.44147 | 2.44266 | 0.00376 | +0.63 | yes |
| M/G/1 weibull(0.7,1) | server.utilization | 0.70000 | 0.70005 | 0.00052 | +0.19 | yes |
| M/G/1 weibull(0.7,1) | server.wait.mean | 4.63519 | 4.63610 | 0.02123 | +0.08 | yes |
| M/G/1 weibull(0.7,1) | customer.time_in_system.mean | 5.90102 | 5.90157 | 0.02175 | +0.05 | yes |
| M/M/1/K K=5 | balked fraction | 0.12602 | 0.12598 | 0.00025 | -0.38 | yes |
| M/M/1/K K=5 | server.utilization | 0.78658 | 0.78662 | 0.00031 | +0.26 | yes |
| M/M/1/K K=5 | server.queue_length.avg | 1.40820 | 1.40841 | 0.00152 | +0.28 | yes |
| M/M/1/K K=5 | server.wait.mean | 1.79029 | 1.79028 | 0.00191 | -0.00 | yes |
| M/M/3/3 Erlang B | blocking fraction | 0.28217 | 0.28219 | 0.00014 | +0.28 | yes |
| M/M/3/3 Erlang B | server.utilization | 0.59819 | 0.59812 | 0.00013 | -1.17 | yes |
| M/M/1+M reneging | reneged fraction | 0.29808 | 0.29825 | 0.00023 | +1.50 | yes |
| M/M/1+M reneging | server.queue_length.avg | 1.78849 | 1.79063 | 0.00196 | +2.18 | yes |
| M/M/1+M reneging | server.utilization | 0.84230 | 0.84238 | 0.00024 | +0.64 | yes |
| M/M/1 priority (Cobham) | wait_hi.mean | 1.14286 | 1.14333 | 0.00109 | +0.86 | yes |
| M/M/1 priority (Cobham) | wait_lo.mean | 5.71429 | 5.71604 | 0.01266 | +0.28 | yes |
| M/M/1 priority (Cobham) | server.wait.mean | 4.00000 | 4.00128 | 0.00819 | +0.31 | yes |
| Jackson tandem + feedback | st1.utilization | 0.57143 | 0.57118 | 0.00040 | -1.22 | yes |
| Jackson tandem + feedback | st2.utilization | 0.71429 | 0.71403 | 0.00050 | -1.03 | yes |
| Jackson tandem + feedback | st1.queue_length.avg | 0.76190 | 0.76212 | 0.00203 | +0.22 | yes |
| Jackson tandem + feedback | st2.queue_length.avg | 1.78571 | 1.78530 | 0.00737 | -0.11 | yes |
| Jackson tandem + feedback | customer.time_in_system.mean | 7.66667 | 7.66664 | 0.01591 | -0.00 | yes |
| M/M/inf | customer.wip | 5.00000 | 5.00160 | 0.00201 | +1.58 | yes |
| M/M/inf | customer.time_in_system.mean | 1.00000 | 1.00034 | 0.00027 | +2.49 | yes |
| M/M/inf | server.utilization | 0.00500 | 0.00500 | 0.00000 | +1.58 | yes |
| M/M/inf | busy_seen.mean | 5.00000 | 5.00099 | 0.00214 | +0.92 | yes |
| M/M/inf | busy_seen.sd | 2.23607 | 2.23546 | 0.00111 | -1.09 | yes |
| Non-homogeneous Poisson | arrivals per replication (mean) | 260.00000 | 259.93527 | 0.15748 | -0.81 | yes |
| Non-homogeneous Poisson | arrivals per replication (variance) | 260.00000 | 258.22354 | 3.60692 | -0.97 | yes |
| LIFO vs FIFO M/M/1 rho=0.8 | server.wait.mean (fifo) | 4.00000 | 3.99705 | 0.00988 | -0.59 | yes |
| LIFO vs FIFO M/M/1 rho=0.8 | server.wait.mean (lifo) | 4.00000 | 4.00169 | 0.01060 | +0.32 | yes |
| LIFO vs FIFO M/M/1 rho=0.8 | server.wait.sd (fifo) | 4.89898 | 4.89424 | 0.01653 | -0.57 | yes |
| LIFO vs FIFO M/M/1 rho=0.8 | sd(lifo) - sd(fifo) > 0 | 0.00000 | 8.66136 | 0.07388 | +232.61 | yes |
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
| Run until done (500 jobs) | finish_time mean | 1500.00000 | 1500.06053 | 0.12584 | +0.94 | yes |
| Run until done (500 jobs) | finish_time variance | 166.66667 | 164.89140 | 2.30994 | -1.51 | yes |
| 95% CI calibration (400 experiments) | coverage of mean time_in_system | 0.95000 | 0.95000 | 0.02136 | +0.00 | yes |

95 of 95 comparisons pass.
