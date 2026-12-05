/**
 * @file localsolvers.c
 * @author David R. Penas
 * @brief File containing function interfaces to use N2SOL local solver with 
 * eSS.
 */


#include <limits.h>
#include <method_module/common_solver_operations.h>
#include <method_module/eSS/parallel_functions_cooperative_eSS.h>
#include <method_module/structure_paralleltestbed.h>
#include <output/output.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "method_module/evaluationinterface.h"

// The nl2sol routines (src_nl2sol/*.f). No header declares them any more, and
// method_module/local_solvers.h does not fit: its prototypes do not match these definitions.
void divset_(int *alg, int *iv, int *liv, int *lv, double *v);
void dn2fb_(int *n, int *p, double *x, double *b, int *iv, int *liv, int *lv, double *v, int *ui, double *ur,
            void *data, int *nproc, void *(*fitnessfunction)(double *, void *));
void dn2gb_(int *n, int *p, double *x, double *b, int *iv, int *liv, int *lv, double *v, int *ui, double *ur,
            void *data, int *nproc, void *(*fitnessfunction)(double *, void *));
#ifdef MPI
#include <mpi.h>
#endif
#ifdef SACESS_OPENMP
#include <omp.h>
#endif

/**
  * @brief this method calls to fortran subroutine to run the local method nl2sol
  * @param double x0 is the initial point
  * @param gradient parameter specify what subroutine is called: dn2gb (with gradient) or dn2fb
  * @param NPROC is the number of parallel processors
  * @param nevals is the number of evaluations spent in the local solver
  * @param exp1 experiment_total struct, the main struct of program.
  * benchmark.
*/

void NL2SOL_pe(double *x0, int gradient, long *nevals, void *exp1, long maxevals, long iter, int *NPROC,  void *(*fitnessfunction)(double*, void*)) {
    int i, counter;
    int *ui;
    int liv, lty, lv, n, p, one, printLevel;
    int* IV;
    double *TY, *B, *X, *V;
    experiment_total *exp;
    int nR;
    double *R;
    output_function *res;
    exp = (experiment_total *) exp1;

    one = 1;
    lty = 10;
    p = (*exp).test.bench.dim;
    res = (output_function *) fitnessfunction(x0, (void *) exp);
    if ( res->size_r > 0 ) {
       n = res->size_r;
    } else n=0;
    deallocateoutputfunction_(res,exp1);
    printLevel = 0;
    //LIV GIVES THE LENGTH OF IV.  IT MUST BE AT LEAST 82 + 4*P.
    liv = 4 * p + 82;

    IV = (int*) malloc(liv * sizeof (int));
    for (i=0;i<liv;i++) IV[i]=0;
    
    TY = (double*) malloc(2 * sizeof (double));
    for (i=0;i<2;i++) TY[i]=0.0;
    
    //LV GIVES THE LENGTH OF V.  THE MINIMUM VALUE
    //FOR LV IS LV0 = 105 + P*(N + 2*P + 21) + 2*N
    lv = 105 + p * (n + 2 * p + 21) + 2 * n;

    V = (double*) malloc(lv * sizeof (double));
    for (i=0;i<lv;i++) V[i]=0.0;
    
    X = (double*) malloc(p * sizeof (double));
    for (i=0;i<p;i++) X[i]=0.0;
    
    ui = (int *) malloc(2 * sizeof (int));
    for (i=0;i<2;i++) ui[i]=0.0;
    
    //Set Options
    //DFAULT(iv,v);								//set defaults (OLD v2.2)

    //DIVSET(ALG, IV, LIV, LV, V) 
    divset_(&one, IV, &liv, &lv, V);

    IV[13] = IV[14] = 0; //no covar

    IV[16] = maxevals; //limit on fevals + gevals
    IV[17] = iter; //max iter

    // C IV[18..23] are Fortran IV(19..24): OUTLEV, PARPRT, PRUNIT, SOLPRT,
    // STATPR and X0PRT. 0 turns each report off; PRUNIT = 0 alone already
    // silences PORT (1 would send it to unit 1, i.e. ./fort.1).
    IV[18] = 0; // no iteration printing
    IV[19] = 0; // no listing of non-default values
    IV[20] = 0; // no output unit
    IV[21] = 0; // no solution printing
    IV[22] = 0; // no summary statistics
    IV[23] = 0; // no initial x printing
    //v[30] = fatol;   
    //v[31] = frtol;
    //V[31] = 1e-9f;
    //V[32] = 1e-9f;
    //MEX Options 

    //The circadian problem fails if you don't specify this
    V[33] = 1e-9f;

    V[41] = 0.0046; // V(DLTFDC) Default = MACHEP^1/3. error tolerance in CVODES 1e-7, 1e-7^-3=0.0046
    V[42] = 3.1623e-4; // V(DLTFDJ) Default = MACHEP^1/2  error tolerance in CVODES 1e-7  1e-7^-2=3.1623e-4

    ui[1] = printLevel;

    B = (double*) malloc(2 * p * sizeof (double));

    counter = 0;

    for (i = 0; i < p; ++i) {
        B[counter++] = exp->test.bench.min_dom[i];
        B[counter++] = exp->test.bench.max_dom[i];
        X[i] = x0[i];
    }
  
    (*exp).execution.inner_ls_evals=0;
    if (gradient) {
        dn2gb_(&n, &p, X, B, IV, &liv, &lv, V, ui, TY, exp1, NPROC, fitnessfunction);
    } else {
        dn2fb_(&n, &p, X, B, IV, &liv, &lv, V, ui, TY, exp1, NPROC, fitnessfunction);
    }

    *nevals = *nevals + exp->execution.inner_ls_evals;

    memmove(x0,X,p*sizeof(double));
    
    free(B);
    free(X);
    free(IV);
    free(V);
    free(ui);
    free(TY);
    B = NULL;
    X = NULL;
    IV = NULL;
    V = NULL;
    ui = NULL;
    TY = NULL;
   
}


/**
 * @brief this method configures all the parameters to call nl2sol local solver
 * @param exp experiment_total struct, the main struct of program.
 * @param idp parallel identification number.
 * @return void function pointer of evaluation function of the selected
 * benchmark.
*/
void callnl2sol_(void * exp1_, void *(*fitnessfunction)(double*, void*),
         double *x0, long *neval, long *maxevals, long *iter, int *NPROC, int *opt) {
    experiment_total *exp1;
    int i, D;
    void *request_recep;

    exp1 = (experiment_total *) exp1_;
    NL2SOL_pe(x0, *opt, neval, exp1, *maxevals, *iter, NPROC,fitnessfunction);

}



int calcr_(int *n, int *p, double *x, int *nf, double *r__, int *lty, double *ty, void* exp1, int *stop, int *NPROC, void *(*fitnessfunction)(double*, void*)) {

    int nr, i;
    experiment_total *exp;
    exp = (experiment_total *) exp1;
    output_function *res;

    if  (exp->test.bench.translation == 1) {
        detranslation( x, exp->execution.transconst, exp->test.bench.dim );
    }

    (*exp).execution.inner_ls_evals++;
    res = (output_function *) fitnessfunction(x, (void *) exp);
    if ( res->size_r > 0 ) {
        for (i=0;i<res->size_r;i++) {
            r__[i]=res->R[i];
        }
    }
    deallocateoutputfunction_(res,exp1);

    if  (exp->test.bench.translation == 1) translation( x, exp->execution.transconst, exp->test.bench.dim );

    return 1;
}


int calcj_(int *n, int* p, double *x, int *nf, double *dr__, 
	int *lty, double *ty, void*exp1, int *stop, int *NPROC, void *(*fitnessfunction)(double*, void*)) {
    experiment_total *exp;
    exp = (experiment_total *) exp1;
    int ndr,i;
    output_function *res;
    exp->execution.inner_ls_evals++;
    res = (output_function *) fitnessfunction(x, (void *) exp);
    if ( res->size_j > 0 ) {
        for (i=0;i<res->size_j;i++) {
            dr__[i]=res->J[i];
        }
    }
    deallocateoutputfunction_(res,exp1);
    return 1;
}



void initlocalsolvervarsess_(void* exp1_){
    experiment_total *exp1;
    local_solver *local_s;

    exp1 = (experiment_total *) exp1_;    
    local_s = exp1->ls;
    local_s->counter = 0;
    local_s->total_local = 0.0;
    local_s->sucess_local = 0.0;
    local_s->state_ls = 0;
    local_s->sucess_interval = 0;
    local_s->num_ls = 0;
}


void addlocalscounteress_(void* exp1_){
    experiment_total *exp1;
    local_solver *local_s;

    exp1 = (experiment_total *) exp1_;    
    local_s = exp1->ls;
    local_s->counter++;
}


void setentervalueess_( void *exp1_, double *fval){
    experiment_total *exp1;
    local_solver *local_s;

    exp1 = (experiment_total *) exp1_;    
    local_s = exp1->ls;
    
    (*local_s).enter_value = *fval;
}
