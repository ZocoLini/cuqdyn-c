function res = cuqdyn1_pipeline(pb, varargin)
%CUQDYN1_PIPELINE The algorithm of CUQDyn1.m on a problem of load_cuqdyn1.
%
%   res = cuqdyn1_pipeline(pb)                          seeded by the caller
%   res = cuqdyn1_pipeline(pb, 'BaseSeed', s, 'TraceDir', d)   layer 5
%
% As the script: the full-data fit, then one fit per left-out time point
% warm-started from it, then the conformal bands of the script's formula. It
% runs sequentially (the script uses parfor). With 'BaseSeed', launch k is
% preceded by rng(BaseSeed + k) and its evaluations are written to
% TraceDir/evals_<k>.txt and its result to TraceDir/theta_<k>.txt, the trace of
% the C side. The fields of res are those of CUQDyn1_Plus that the harness
% reads; Cov_p and std_y are empty (there is no hidden state).

p = inputParser;
p.addParameter('BaseSeed', [], @isnumeric);
p.addParameter('TraceDir', '', @(s) ischar(s) || isstring(s));
p.parse(varargin{:});
base = p.Results.BaseSeed;
trace_dir = char(p.Results.TraceDir);
if ~isempty(trace_dir) && ~exist(trace_dir, 'dir'), mkdir(trace_dir); end

times = pb.times;
data = pb.observed_data;
m = pb.m;
n = size(data, 2);
y0_bands = pb.y0_data;

problem.f = cuqdyn1_objective(@recorded_cost);
problem.x_L = pb.lb_params;
problem.x_U = pb.ub_params;
problem.x_0 = pb.guess_params;
trace = zeros(0, pb.n_params + 1);

seed(0);
r = MEIGO(problem, pb.meigo_opts, 'ESS', times, data);
flush(0, r);
theta_hat = r.xbest(:).';
media_tot = solve(theta_hat);

problem.x_0 = theta_hat;
media_matrix = NaN(m, pb.nstates, m - 1);
resid_loo = zeros(m - 1, n);
loo_params = zeros(m - 1, pb.n_params);
for i = 2:m
    k = i - 1;
    trace = zeros(0, pb.n_params + 1);
    seed(k);
    keep = [1:i-1, i+1:m];
    r = MEIGO(problem, pb.meigo_opts, 'ESS', times(keep), data(keep, :));
    flush(k, r);
    media = solve(r.xbest(:).');
    loo_params(k, :) = r.xbest;
    resid_loo(k, :) = abs(data(i, :) - media(i, :));
    media_matrix(:, :, k) = media;
end

% The band formula of CUQDyn1.m (its media_matrix(:, :, i) is ours (:, :, i - 1)).
alp = pb.alp;
q_low = zeros(m, n);
q_up = zeros(m, n);
q_low(1, :) = y0_bands;
q_up(1, :) = y0_bands;
for j = 1:n
    for i = 2:m
        lo = zeros(m - 1, 1);
        hi = zeros(m - 1, 1);
        for k = 1:(m - 1)
            lo(k) = media_matrix(i, j, k) - resid_loo(k, j);
            hi(k) = media_matrix(i, j, k) + resid_loo(k, j);
        end
        q_low(i, j) = quantile(lo, alp);
        q_up(i, j) = quantile(hi, 1 - alp);
    end
end

res = struct('parameters_init', theta_hat, 'loo_params', loo_params, ...
    'resid_loo', resid_loo, 'media_tot', media_tot, 'media_matrix', media_matrix, ...
    'UQ_lower', q_low, 'UQ_upper', q_up, 'Cov_p', [], 'std_y', []);

    function seed(k)
        if ~isempty(base)
            rng(base + k, 'twister');
            fprintf('launch %d (seed %d)\n', k, base + k);
        end
    end
    function Y = solve(x)
        % The trajectories start from the data row, as in the script.
        [~, Y] = pb.integrate(y0_bands, times, x);
    end
    function [J, g, R] = recorded_cost(x, varargin)
        [J, g, R] = pb.cost(x, varargin{:});
        if ~isempty(trace_dir)
            trace(end + 1, :) = [x(:).' J];
        end
    end
    function flush(k, r)
        if ~isempty(trace_dir)
            write_trace(fullfile(trace_dir, sprintf('evals_%d.txt', k)), trace);
            write_trace(fullfile(trace_dir, sprintf('theta_%d.txt', k)), [r.xbest(:).' r.fbest]);
        end
    end
end
