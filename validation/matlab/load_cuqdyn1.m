function pb = load_cuqdyn1(st, o)
%LOAD_CUQDYN1 A problem whose MATLAB side is a CUQDyn1.m script of the original CUQDyn.
%
%   pb = load_cuqdyn1(st, o)     called by load_problem for "matlab_kind cuqdyn1"
%
% st is the settings of run_validation.sh and o the options of load_problem.
% st.matlab_problem is a CUQDyn/Matlab/<example>/ directory: CUQDyn1.m, its
% utils/ and its data folder. The script is not a function, so its problem is
% read by running it up to the full-data fit: data, bounds, initial point, eSS
% options, alp and, when it has them, the true parameters. The dynamics and
% the initial condition of the cost come from the cost function the script
% names (problem.f).
%
% The fields are those load_problem returns, plus pb.kind = 'cuqdyn1'. As for
% CUQDyn1_Plus, the problem is the script's and the run settings (rtol, atol)
% are the C side's: the cost and the trajectories integrate with ode15s (or
% CVODES, for layer 5) at those tolerances, where the script uses ode15s
% defaults for the cost and ode45 defaults for the trajectories.

here = fileparts(mfilename('fullpath'));
repo = fullfile(here, '..', '..');
exdir = char(st.matlab_problem);
script = fullfile(exdir, 'CUQDyn1.m');
if ~isfile(script)
    error('load_cuqdyn1:script', 'CUQDyn1.m not found in %s', exdir);
end

% CUQDyn1_Plus provides ODE_solve (layer 2 sensitivities) and MEIGO.
matlab_repo = field_or(st, 'matlab_repo');
if isempty(matlab_repo), matlab_repo = fullfile(repo, 'CUQDyn1_Plus'); end
addpath(fullfile(matlab_repo, 'src'));
meigo = field_or(st, 'meigo');
if isempty(meigo), meigo = fullfile(repo, 'CUQDyn', 'Matlab', 'MEIGO64-master'); end
pb.has_meigo = isfolder(meigo);
if pb.has_meigo, addpath(genpath(meigo)); end
pb.meigo_dir = meigo;
% The functions of the example; not its other folders, which may carry an
% objf_nl2sol.m of their own.
if isfolder(fullfile(exdir, 'utils')), addpath(fullfile(exdir, 'utils')); end
addpath(exdir);

d = read_script(exdir, script);

pb.kind = 'cuqdyn1';
pb.exdir = exdir;
[~, base] = fileparts(exdir);
pb.matlab_name = base;
pb.matlab_definition = ['CUQDyn1.m of ' base];
pb.name = char(st.name);
pb.settings = st;

% The cost function of the script: its dynamics and its initial condition.
cost_text = fileread(which(d.problem.f));
tok = regexp(cost_text, 'ode15s\(\s*@(\w+)\s*,\s*texp\s*,\s*(\[[^\]]*\]|[^,]+?)\s*,', 'tokens', 'once');
if isempty(tok)
    error('load_cuqdyn1:cost', 'cannot find the ode15s call of %s', d.problem.f);
end
pb.dynamics = str2func(tok{1});
pb.y0 = reshape(eval(tok{2}), 1, []);
pb.y0_data = d.data_matrix(1, 2:end);

pb.times = d.data_matrix(:, 1);
pb.observed_data = d.data_matrix(:, 2:end);
pb.all_state_data = pb.observed_data;
pb.nstates = d.nstate;
pb.observed_idx = 1:size(pb.observed_data, 2);
pb.m = numel(pb.times);
pb.n_params = numel(d.problem.x_L);
pb.lb_params = d.problem.x_L(:).';
pb.ub_params = d.problem.x_U(:).';
pb.guess_params = d.problem.x_0(:).';
pb.alp = st.alp;
pb.maxeval = st.maxeval;

% Run settings from the C side.
atol = st.atol(:).';
if numel(unique(atol)) == 1, atol = atol(1); end
pb.ode_opts = odeset('RelTol', st.rtol, 'AbsTol', atol);
switch lower(char(o.Solver))
    case 'ode15s'
        pb.integrate = @(y0, t, x) ode15s(@(tt, y) pb.dynamics(tt, y, x), t, y0, pb.ode_opts);
    case 'cvodes'
        pb.integrate = @(y0, t, x) cvodes_solver(pb.dynamics, t, y0, pb.ode_opts, x);
    otherwise
        error('load_cuqdyn1:solver', 'Unknown Solver "%s" (ode15s|cvodes).', char(o.Solver));
end
pb.cost = @(x, texp, yexp) sse_cost(pb, x, texp, yexp);

% eSS as the script sets it, with the budget of the run.
mo = d.opts;
mo.maxeval = pb.maxeval;
mo.inter_save = 0;
mo.iterprint = 0;
if ~isempty(char(o.LocalSolver))
    mo.local.solver = char(o.LocalSolver);
end
pb.meigo_opts = mo;
pb.meigo_args = @(t, y) {t, y};
pb.opts.cost.residual_model = 'none';

% The truth: the script's true parameters when it has them, otherwise
% (real data) the data, so that the coverage is that of the data. Layer 2
% then integrates at the estimate the example published (Results_*CUQDyn1*/),
% a point in the region the fits explore, or else at the initial point.
pb.has_truth = isfield(d, 'p') && numel(d.p) == pb.n_params;
if pb.has_truth
    pb.true_params = d.p(:).';
    [~, pb.Y_true] = ode15s(@(t, y) pb.dynamics(t, y, pb.true_params), pb.times, pb.y0, pb.ode_opts);
else
    pb.true_params = published_estimate(exdir, pb.n_params, pb.guess_params);
    pb.Y_true = pb.observed_data;
end

pb.checks = compare_sides(pb, st, d);
bad = pb.checks(~[pb.checks.ok] & ~[pb.checks.warning]);
if o.Strict && ~isempty(bad)
    msg = '';
    for i = 1:numel(bad)
        msg = [msg sprintf('  %s: C side %s, MATLAB side %s\n', bad(i).report{:})]; %#ok<AGROW>
    end
    error('load_cuqdyn1:mismatch', 'The C and MATLAB definitions of "%s" disagree:\n%s', pb.name, msg);
end
end

%% ------------------------------------------------------------------ local --

function d = read_script(exdir, script)
% Runs the script up to its first MEIGO call, in its own directory, and
% returns its workspace.
text = fileread(script);
cut = regexp(text, '\n[^\n]*=\s*MEIGO\(', 'once');
if isempty(cut)
    error('load_cuqdyn1:script', 'no MEIGO call in %s', script);
end
text = text(1:cut);
text = regexprep(text, '^[ \t]*(clear|close)\>[^\n]*$', '', 'lineanchors');
d = run_prefix(exdir, text);
for f = {'data_matrix', 'nstate', 'problem', 'opts'}
    if ~isfield(d, f{1})
        error('load_cuqdyn1:script', '%s does not define %s before the fit', script, f{1});
    end
end
if ~isfield(d, 'alp'), d.alp = NaN; end
end

function d = run_prefix(exdir, cuqdyn1_text)
old = cd(exdir);
back = onCleanup(@() cd(old));
w = warning('off', 'all');
restore = onCleanup(@() warning(w));
eval(cuqdyn1_text);
clear back restore old w exdir
names = who;
d = struct();
for i = 1:numel(names)
    if ~strcmp(names{i}, 'cuqdyn1_text')
        d.(names{i}) = eval(names{i});
    end
end
end

function [J, g, R] = sse_cost(pb, x, texp, yexp)
% The cost of the script: plain squared residuals of every state.
g = 0;
try
    [~, y] = pb.integrate(pb.y0, texp, x);
catch
    y = [];
end
if ~isequal(size(y), size(yexp)) || any(~isfinite(y(:)))
    R = 1e10 * ones(numel(yexp), 1);
    J = sum(R .^ 2);
    return;
end
R = reshape(y - yexp, [], 1);
J = sum(R .^ 2);
end

function x = published_estimate(exdir, n_params, fallback)
x = fallback;
files = dir(fullfile(exdir, 'Results_*CUQDyn1*', '*.mat'));
for i = 1:numel(files)
    S = load(fullfile(files(i).folder, files(i).name), 'parameters_init');
    if isfield(S, 'parameters_init') && numel(S.parameters_init) == n_params
        x = S.parameters_init(:).';
        return;
    end
end
end

function v = field_or(st, name)
v = '';
if isfield(st, name), v = char(string(st.(name))); end
end

function checks = compare_sides(pb, st, d)
tol = 1e-9;
checks = struct('field', {}, 'ok', {}, 'warning', {}, 'report', {});
    function add(field, c_val, m_val, rel_tol, warning)
        c_val = c_val(:).'; m_val = m_val(:).';
        ok = isequal(size(c_val), size(m_val)) && ...
            all(abs(c_val - m_val) <= rel_tol * max(abs(m_val), realmin));
        r = {field, mat2str(c_val, 12), mat2str(m_val, 12)};
        checks(end + 1) = struct('field', field, 'ok', ok, 'warning', warning, 'report', {r});
    end
add('n_states', st.n_states, pb.nstates, tol, false);
add('n_params', st.n_params, pb.n_params, tol, false);
add('m (time points)', st.m, pb.m, tol, false);
add('times', st.times, pb.times, tol, false);
add('y0 (of the cost)', st.y0, pb.y0, tol, false);
add('observed_idx', st.observed_idx, pb.observed_idx, tol, false);
add('lower bounds', st.lb, pb.lb_params, tol, false);
add('upper bounds', st.ub, pb.ub_params, tol, false);
add('initial point', st.x0, pb.guess_params, tol, false);
add('alp', st.alp, d.alp, tol, false);
add('maxeval (the script''s)', st.maxeval, d.opts.maxeval, tol, true);
ok = strcmpi(char(st.residual_model), 'none');
checks(end + 1) = struct('field', 'residual_model', 'ok', ok, 'warning', false, ...
    'report', {{'residual_model', char(st.residual_model), 'none'}});
add('y0 of the bands (the data row)', st.y0, pb.y0_data, tol, true);
end
