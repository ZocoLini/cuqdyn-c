function [J, g, R] = cuqdyn1_objective(x, varargin)
%CUQDYN1_OBJECTIVE The cost of a CUQDyn1.m problem as MEIGO's nl2sol wants it.
%
%   problem.f = cuqdyn1_objective(handle)   registers handle, returns this name
%   [J, g, R] = cuqdyn1_objective(x, texp, yexp)   what MEIGO then calls
%
% With nl2sol, MEIGO asks nargout(problem.f) for three outputs, which a nested
% or anonymous handle cannot answer; a function file can. The handle is kept
% in the root appdata. MEIGO also writes an objf_nl2sol.m into the current
% directory, so the first registration moves this MATLAB into a directory of
% its own: runs side by side would overwrite each other's file.
if isa(x, 'function_handle')
    setappdata(0, 'cuqdyn1_objective', x);
    if ~isappdata(0, 'cuqdyn1_workdir')
        addpath(fileparts(mfilename('fullpath')));
        work = tempname;
        mkdir(work);
        cd(work);
        setappdata(0, 'cuqdyn1_workdir', work);
    end
    J = 'cuqdyn1_objective';
    return;
end
f = getappdata(0, 'cuqdyn1_objective');
[J, g, R] = f(x, varargin{:});
end
